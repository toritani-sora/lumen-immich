[CmdletBinding()]
param([switch]$Online,[switch]$Test)
$ErrorActionPreference = 'Stop'
Push-Location -LiteralPath $PSScriptRoot
$prior = @{}
foreach ($v in 'ANDROID_HOME','JAVA_HOME','LUMEN_ANDROID_PASS','LUMEN_ANDROID_KEY') { $prior[$v] = [Environment]::GetEnvironmentVariable($v) }
try {
    if (!$env:JAVA_HOME) { $env:JAVA_HOME = Join-Path $env:ProgramFiles 'Android\Android Studio\jbr' }
    if (!$env:ANDROID_HOME) { $env:ANDROID_HOME = if ($env:ANDROID_SDK_ROOT) {$env:ANDROID_SDK_ROOT} else {Join-Path $env:LOCALAPPDATA 'Android\Sdk'} }
    if (!(Test-Path -LiteralPath "$env:ANDROID_HOME\platforms\android-36\android.jar")) { throw 'Install Android SDK 36 and build-tools 36.0.0 or set ANDROID_HOME.' }
    if (!(Test-Path -LiteralPath "$env:JAVA_HOME\bin\keytool.exe")) { throw 'Install JDK 21 or set JAVA_HOME.' }
    $gradle = Get-ChildItem "$HOME\.gradle\wrapper\dists\gradle-9.1.0-bin\*\gradle-9.1.0\bin\gradle.bat" -ErrorAction SilentlyContinue | Select-Object -First 1 -ExpandProperty FullName
    if (!$gradle) { $gradle = (Get-Command gradle.bat -ErrorAction Stop).Source }
    if ((Get-FileHash -LiteralPath '.\app\libs\core-3.5.4.jar').Hash -ne '71DE5D89341B5FCF5DD89DA7F44E84D825D0E084CDF3EC77C9ABE26B0F0CEB13') { throw 'ZXing dependency hash mismatch.' }

    if (!$env:LUMEN_ANDROID_KEY -and !$env:LUMEN_ANDROID_PASS) {
        $keys = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\.build\android-signing'))
        [void][IO.Directory]::CreateDirectory($keys)
        $env:LUMEN_ANDROID_KEY = Join-Path $keys 'lumen-release.p12'
        $passFile = Join-Path $keys 'password.txt'
        if (!(Test-Path -LiteralPath $passFile) -and !(Test-Path -LiteralPath $env:LUMEN_ANDROID_KEY)) {
            $bytes = [byte[]]::new(32)
            $rng = [Security.Cryptography.RandomNumberGenerator]::Create()
            try { $rng.GetBytes($bytes) } finally { $rng.Dispose() }
            $env:LUMEN_ANDROID_PASS = [Convert]::ToBase64String($bytes)
            & "$env:JAVA_HOME\bin\keytool.exe" -genkeypair -noprompt -alias lumen -keystore $env:LUMEN_ANDROID_KEY -storetype PKCS12 -storepass:env LUMEN_ANDROID_PASS -keypass:env LUMEN_ANDROID_PASS -keyalg RSA -keysize 3072 -sigalg SHA256withRSA -validity 10950 -dname 'CN=Lumen Mobile'
            if ($LASTEXITCODE -ne 0) { throw 'Key generation failed.' }
            [IO.File]::WriteAllText($passFile, $env:LUMEN_ANDROID_PASS)
        } else {
            if (!(Test-Path -LiteralPath $passFile) -or !(Test-Path -LiteralPath $env:LUMEN_ANDROID_KEY)) { throw 'Incomplete Android signing key backup.' }
            $env:LUMEN_ANDROID_PASS = [IO.File]::ReadAllText($passFile).Trim()
        }
    }
    if (!$env:LUMEN_ANDROID_PASS -or !$env:LUMEN_ANDROID_KEY) { throw 'Both signing parameters are required.' }
    $tasks = @('--console=plain','--no-configuration-cache',':app:assembleRelease')
    if (!$Online) { $tasks += '--offline' }
    if ($Test) { $tasks += ':app:lintRelease' }
    & $gradle @tasks
    if ($LASTEXITCODE -ne 0) { throw 'Gradle failed. For the first build, use -Online to download Gradle dependencies.' }
    if ($Test) {
        $jar = "$env:ANDROID_HOME\platforms\android-36\android.jar"
        $checks = Join-Path $PSScriptRoot 'build\address-checks'
        [void][IO.Directory]::CreateDirectory($checks)
        & "$env:JAVA_HOME\bin\javac.exe" --release 17 -encoding UTF-8 -cp $jar -d $checks 'app\src\main\java\jp\lumenstudio\mobile\Server.java' 'app\src\main\java\jp\lumenstudio\mobile\LocalEngine.java' 'checks\AddressProbe.java'
        if ($LASTEXITCODE) { throw 'Android endpoint test compilation failed.' }
        & "$env:JAVA_HOME\bin\java.exe" -cp "$checks;$jar" jp.lumenstudio.mobile.AddressProbe
        if ($LASTEXITCODE) { throw 'Android endpoint validation failed.' }
    }
    $apk = 'app\build\outputs\apk\release\app-release.apk'
    & "$env:ANDROID_HOME\build-tools\36.0.0\apksigner.bat" verify --verbose --print-certs $apk
    if ($LASTEXITCODE -ne 0) { throw 'APK signature verification failed.' }
    Get-FileHash -LiteralPath $apk | Format-List Hash,Path
} finally {
    foreach ($v in $prior.Keys) { [Environment]::SetEnvironmentVariable($v, $prior[$v]) }
    Pop-Location
}
