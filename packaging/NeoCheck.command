#!/bin/bash
# Offline macOS smoke test. Leave the script beside Lumen.app in a writable folder.
set -eu
umask 077
export PATH=/usr/bin:/bin:/usr/sbin:/sbin
unset CDPATH
cd -P "$(dirname "$0")"
app="$PWD/Lumen.app"
exe="$app/Contents/MacOS/Lumen"
report=$(mktemp "./Lumen-Check-$(date +%Y%m%d-%H%M%S)-XXXXXX")
mv -n "$report" "$report.txt"
report="$PWD/$report.txt"
work=$(mktemp -d /tmp/LumenNeo.XXXXXXXX)
pid=''
step='初期化'
log() { printf '%s\n' "$*" | tee -a "$report"; }
stop_server() {
    if [ -n "$pid" ]; then
        kill "$pid" 2>/dev/null || :
        wait "$pid" 2>/dev/null || :
        pid=''
    fi
}
finish() {
    result=$?
    trap - EXIT HUP INT TERM
    set +e
    stop_server
    cd /
    case "$work" in /tmp/LumenNeo.????????) rm -rf "$work" ;; esac
    if [ "$result" -eq 0 ]; then
        log 'PASS  サンプルでの検証が完了しました。'
    else
        log "FAIL  $step で停止しました（終了コード $result）。"
    fi
    printf '検証結果は NeoCheck.command の隣の %s に保存しました。\n' "$(basename "$report")"
    exit "$result"
}
trap finish EXIT
trap 'exit 130' HUP INT TERM
cd "$work"
export LUMEN_HOME="$work/profile" LUMEN_PORT=0 TMPDIR="$work/"
field() { plutil -extract "$2" raw -o - "$1"; }
step='Macとアプリの確認'
log 'Lumen macOS 動作検証'
model=$(system_profiler SPHardwareDataType -json | field - SPHardwareDataType.0.machine_name) || model='Mac'
log "$model ($(sysctl -n hw.model))  $(sysctl -n machdep.cpu.brand_string)  $(uname -m)"
log "macOS $(sw_vers -productVersion)"
[ -x "$exe" ]
version=$(field "$app/Contents/Info.plist" CFBundleShortVersionString)
log "Lumen $version"
step='アプリのコード署名'
if ! codesign --verify --deep --strict "$app" 2>signature.log; then
    log "$(sed -e "s|^.*Lumen.app:|Lumen.app:|" signature.log | head -n 1)"
    exit 1
fi
log 'OK  アプリのコード署名とファイルの整合性'
step='AIランタイムとJPEGの初期化'
"$exe" --check >check.log 2>&1
log 'OK  AIランタイムの読込とJPEGプレビュー'

request() {
    kill -0 "$pid"
    endpoint=$1
    dest=$2
    shift 2
    curl -q --noproxy '*' --silent --show-error --fail --connect-timeout 3 --max-time 360 \
        -H 'X-Lumen: 1' -H 'Content-Type: application/json' -o "$dest" \
        "http://127.0.0.1:$port/api/$endpoint" "$@"
}
start_server() {
    step='一時サーバー起動'
    "$exe" --server >server.log 2>&1 &
    pid=$!
    # Read the kernel-assigned port from this child, never from a running user instance.
    for ((i=0; i<150; i++)); do
        kill -0 "$pid"
        port=$(lsof -nP -a -p "$pid" -iTCP -sTCP:LISTEN -Fn |
            awk -F: '/^n127\.0\.0\.1:[0-9]+$/ { print $2; exit }')
        [ -n "$port" ] && break
        sleep 0.2
    done
    [ -n "$port" ]
    request status status.json
    [ "$(field status.json engine)" = Rust ]
    [ "$(field status.json connected)" = false ]
    [ "$(field status.json local)" = 0 ]
    [ "$(field status.json gradeGraph)" = 1 ]
}
hex() { od -An -tx1 -j "$2" -N "$3" "$1" | tr -d '[:space:]'; }
check_png() {
    [ "$(hex "$1" 0 8)" = 89504e470d0a1a0a ]
    [ "$(hex "$1" 24 2)" = 1002 ]  # 16 bits per component, RGB
}
different() {
    local rc=0
    cmp -s "$1" "$2" || rc=$?
    [ "$rc" = 1 ]
}
name() { if [ "$1" = s20 ]; then printf 'DNG'; else printf 'JPEG'; fi; }
nodes='[{"id":1,"inputs":[0],"params":{"exposure":4}},{"id":2,"inputs":[1],"params":{"exposure":-4}}]'
bright="{\"gradeGraph\":{\"nodes\":$nodes,\"output\":1}}"
restore="{\"gradeGraph\":{\"nodes\":$nodes,\"output\":2}}"
start_server
log "OK  ローカル現像サービス起動（AI候補 $(field status.json ai.device)）"
for id in s00 s20; do
    kind=$(name "$id")
    step="$kind のプレビュー"
    request "photo/$id" photo.json
    [ "$(field photo.json source)" = sample ]
    if [ "$id" = s20 ]; then [ "$(field photo.json raw)" = true ]; fi
    request "render/$id" base.jpg -d '{"thumbnail":true,"edge":640,"edits":{}}'
    request "render/$id" bright.jpg -d "{\"thumbnail\":true,\"edge\":640,\"edits\":$bright}"
    [ "$(hex base.jpg 0 2)" = ffd8 ]
    [ "$(hex bright.jpg 0 2)" = ffd8 ]
    different base.jpg bright.jpg
    step="$kind のノード保存"
    request "save/$id" saved.json -d "{\"edits\":$bright}"
    [ "$(field saved.json saved)" = true ]
    log "OK  $kind のプレビュー、露出変更、ノード保存"
done
stop_server
start_server
for id in s00 s20; do
    kind=$(name "$id")
    step="$kind のノード再読込"
    request "photo/$id" photo.json
    [ "$(field photo.json edits.gradeGraph.output)" = 1 ]
    step="$kind の16ビットPNG書き出し"
    opts="\"ids\":[\"$id\"],\"format\":\"png\""
    request export original.png -d "{$opts,\"edits\":{}}"
    request export saved.png -d "{$opts}"
    check_png original.png
    check_png saved.png
    different original.png saved.png
    step="$kind のノード間の階調復元"
    request export recovered.png -d "{$opts,\"edits\":$restore}"
    check_png recovered.png
    cmp -s original.png recovered.png
    log "OK  $kind の保存後の再読込、RGB16 PNG、FP32ノードの +4 → −4 EV で元のPNGと完全一致"
done
step='AIノイズ除去'
log 'AIノイズ除去を実行中です。初回はモデルの準備に数分かかる場合があります。'
request render/s20 clean.jpg -d '{"thumbnail":true,"edge":640,"edits":{"ai":100}}'
[ "$(hex clean.jpg 0 2)" = ffd8 ]
different base.jpg clean.jpg
request status status.json
log "OK  DNGのAIノイズ除去（推論後のデバイス表示 $(field status.json ai.device)）"
