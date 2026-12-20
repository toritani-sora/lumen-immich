//! End-to-end tests against a temporary loopback HTTP server, never a real account.

use base64::{engine::general_purpose::STANDARD, Engine};
use lumen_immich::{is_raw, ImmichClient, ImmichError, Narrow};
use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    thread::{self, JoinHandle},
    time::Duration,
};

const KEY: &str = "local-test";
const HOST: &str = "https://photos.invalid";

struct Request {
    route: String,
    data: Vec<u8>,
}
impl Request {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.data).unwrap()
    }
}

struct Reply(u16, Vec<u8>);
fn ok(value: Value) -> Reply {
    Reply(200, serde_json::to_vec(&value).unwrap())
}
fn version(major: u64) -> Reply {
    ok(json!({"major":major,"minor":2}))
}

fn mock(replies: Vec<Reply>) -> (ImmichClient, JoinHandle<Vec<Request>>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let url = format!("http://{}/api/", listener.local_addr().unwrap());
    let thread = thread::spawn(move || {
        let mut requests = Vec::new();
        for Reply(code, response) in replies {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut reader = BufReader::new(&socket);
            let mut lines = reader.by_ref().lines();
            let line = lines.next().unwrap().unwrap();
            let route = line.strip_suffix(" HTTP/1.1").unwrap().to_string();
            assert!(!route.contains(KEY));
            let mut length = 0;
            let mut valid = false;
            for line in lines {
                let line = line.unwrap();
                if line.is_empty() {
                    break;
                }
                let (name, value) = line.split_once(':').unwrap();
                match name.to_ascii_lowercase().as_str() {
                    "content-length" => length = value.trim().parse().unwrap(),
                    "x-api-key" => valid = value.trim() == KEY,
                    _ => (),
                }
            }
            assert!(valid);
            let mut data = vec![0; length];
            reader.read_exact(&mut data).unwrap();
            requests.push(Request { route, data });
            write!(
                socket,
                "HTTP/1.1 {code} mock\r\nContent-Length: {}\r\nConnection: close\r\n",
                response.len()
            )
            .unwrap();
            if code == 302 {
                socket
                    .write_all(b"Location: /api/do-not-follow\r\n")
                    .unwrap();
            }
            socket.write_all(b"\r\n").unwrap();
            socket.write_all(&response).unwrap();
        }
        requests
    });
    (ImmichClient::new(&url, KEY).unwrap(), thread)
}

#[test]
fn credentials_and_namespaces_are_compatible_with_previous_clients() {
    for url in [
        "ftp://server",
        "https://user@server",
        "https://bad\\@server",
        "https://host/path?api=key",
        "http://server:99999",
    ] {
        assert!(ImmichClient::new(url, KEY).is_err());
    }
    assert!(ImmichClient::new(HOST, "one\r\ntwo").is_err());
    let c = ImmichClient::new(HOST, KEY).unwrap();
    assert_eq!(c.scope, "399296926d35c5d15bdfc003");
    assert_ne!(
        c.scope,
        ImmichClient::new(HOST, "another-account").unwrap().scope
    );
    assert!(c.thumbnail("../other", false).is_err());
    assert!(is_raw("photo.Cr3") && is_raw(".NEF") && is_raw("dng") && !is_raw("photo.dng.jpg"));
}

#[cfg(windows)]
#[test]
fn dpapi_encrypts_credentials_and_detects_tampering() {
    use lumen_immich::{clear_config, load_config, save_config};
    let tmp = tempfile::tempdir().unwrap();
    let dest = tmp.path().join("private/connection.dat");
    assert_eq!(load_config(&dest).unwrap(), None);
    save_config(&dest, HOST, KEY).unwrap();
    let saved = fs::read(&dest).unwrap();
    for text in [KEY, HOST] {
        assert!(!saved
            .windows(text.len())
            .any(|bytes| bytes == text.as_bytes()));
    }
    assert_eq!(
        load_config(&dest).unwrap().unwrap(),
        (format!("{HOST}/api"), KEY.to_owned())
    );
    fs::write(&dest, &saved[..saved.len() / 2]).unwrap();
    assert!(load_config(&dest).is_err());
    save_config(&dest, &format!("{HOST}/api/"), KEY).unwrap();
    clear_config(&dest).unwrap();
    assert!(!dest.exists());
}

#[test]
fn never_forward_keys_to_redirects_or_echo_error_pages() {
    let (c, worker) = mock(vec![
        Reply(302, vec![]),
        Reply(403, KEY.as_bytes().to_vec()),
    ]);
    let error = c.test().unwrap_err();
    assert_eq!(
        error.downcast_ref::<ImmichError>().unwrap().status_code,
        502
    );
    let error = c.test().unwrap_err();
    assert_eq!(
        error.downcast_ref::<ImmichError>().unwrap().status_code,
        403
    );
    assert!(error.to_string().contains("asset.read"));
    assert!(!error.to_string().contains(KEY));
    assert!(worker
        .join()
        .unwrap()
        .iter()
        .all(|r| r.route == "POST /api/search/metadata"));
}

#[test]
fn grouped_raw_search_reuses_cursor_in_clones_and_separates_queries() {
    let image = json!({"id":"img","type":"IMAGE","originalFileName":"01.NEF",
        "isFavorite":true,"exifInfo":{"iso":800,"exifImageWidth":3024}});
    let (c, worker) = mock(vec![
        ok(json!([{"id":"album","albumName":"Travel","assetCount":2}])),
        version(3),
        ok(json!({"assets":{"items":[image],"nextCursor":"opaque"}})),
        ok(json!({"assets":{"items":[],"nextCursor":null}})),
        ok(image),
    ]);
    assert_eq!(c.albums().unwrap()[0]["name"], "Travel");
    let first = c.search(1, 5, "", true, "album", true, &Narrow::default()).unwrap();
    assert_eq!(first["items"][0]["width"], 3024);
    assert_eq!(first["next"], 2);
    assert!(c.search(2, 5, "different", true, "album", true, &Narrow::default()).is_err());
    let second = c.clone().search(2, 5, "", true, "album", true, &Narrow::default()).unwrap();
    assert!(second["next"].is_null());
    assert_eq!(c.info("img").unwrap(), first["items"][0]);
    let requests = worker.join().unwrap();
    let params = requests[2].json();
    assert_eq!(params["filter"]["albumIds"]["any"], json!(["album"]));
    assert!(params["filter"].get("visibility").is_none());
    assert!(params["filter"]["or"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v["originalFileName"]["endsWith"] == ".nef"));
    assert_eq!(requests[3].json()["cursor"], "opaque");
}

#[test]
fn library_filter_asks_the_server_for_unfiled_and_tagged_photos() {
    let tag = "11111111-2222-3333-4444-555555555555";
    let image = json!({"id":"img","type":"IMAGE","originalFileName":"a.jpg",
        "people":[{"name":"Aoi"},{"name":""},{"name":"  Ren "}]});
    let (c, worker) = mock(vec![
        version(3),
        ok(json!({"assets":{"items":[image.clone()],"nextCursor":null}})),
        ok(json!([{"id":tag,"name":"Trip","value":"Travel/Trip"},{"id":tag,"value":""}])),
    ]);
    let narrow = Narrow { no_album: true, tag: tag.into() };
    let data = c.search(1, 5, "", false, "", false, &narrow).unwrap();
    assert_eq!(data["items"][0]["people"], json!(["Aoi", "Ren"]));
    let tags = c.tags().unwrap();
    assert_eq!(tags, json!([{"id":tag,"name":"Travel/Trip"}]));
    assert!(c.search(1, 5, "", false, "", false, &Narrow { no_album: false, tag: "../x".into() }).is_err());
    let requests = worker.join().unwrap();
    let params = requests[1].json();
    assert_eq!(params["filter"]["hasAlbums"]["eq"], false);
    assert_eq!(params["filter"]["tagIds"]["any"], json!([tag]));
    assert_eq!(params["withPeople"], true);
    assert_eq!(requests[2].route, "GET /api/tags");

    let (c, worker) = mock(vec![
        version(2),
        ok(json!({"assets":{"items":[image],"nextPage":null}})),
    ]);
    c.search(1, 5, "", false, "", false, &narrow).unwrap();
    let params = worker.join().unwrap()[1].json();
    assert_eq!(params["isNotInAlbum"], true);
    assert_eq!(params["tagIds"], json!([tag]));
}

#[test]
fn legacy_search_skips_pages_without_raw_files() {
    let (c, worker) = mock(vec![
        version(2),
        ok(
            json!({"assets":{"items":[{"type":"IMAGE","id":"a","originalFileName":"1.jpg"}],"nextPage":"2"}}),
        ),
        ok(
            json!({"assets":{"items":[{"type":"IMAGE","id":"b","originalFileName":"2.dng"}],"nextPage":"3"}}),
        ),
    ]);
    let data = c.search(1, 1, "DSC", true, "album", true, &Narrow::default()).unwrap();
    assert_eq!(data["next"], 3);
    assert_eq!(data["items"][0]["name"], "2.dng");
    let second = worker.join().unwrap()[2].json();
    assert_eq!(second["page"], 2);
    assert_eq!(second["originalFileName"], "DSC");
}

#[test]
fn originals_must_pass_checksum_before_replacing_cache() {
    let input = b"NEF data".repeat(100_000);
    let hash = STANDARD.encode(Sha1::digest(&input));
    let (c, worker) = mock(vec![Reply(200, input.clone()), Reply(200, input.clone())]);
    let tmp = tempfile::tempdir().unwrap();
    let dest = tmp.path().join("image.nef");
    fs::write(&dest, b"original").unwrap();
    assert!(c.download("img", &dest, Some("wrong-hash")).is_err());
    assert_eq!(fs::read(&dest).unwrap(), b"original");
    assert_eq!(tmp.path().read_dir().unwrap().count(), 1);
    assert_eq!(c.download("img", &dest, Some(&hash)).unwrap(), dest);
    assert_eq!(fs::read(&dest).unwrap(), input);
    for req in worker.join().unwrap() {
        assert_eq!(req.route, "GET /api/assets/img/original?edited=false");
    }
}

#[test]
fn thumbnail_rejects_active_content() {
    let (c, worker) = mock(vec![
        Reply(200, b"<html>not an image</html>".to_vec()),
        Reply(200, b"RIFFxxxxWEBP".to_vec()),
        Reply(200, b"\xff\x0a\x01".to_vec()),
    ]);
    assert!(c.thumbnail("img", false).is_err());
    assert_eq!(c.thumbnail("img", true).unwrap().1, "image/webp");
    assert_eq!(c.thumbnail("img", true).unwrap().1, "image/jxl");
    assert_eq!(
        worker.join().unwrap()[1].route,
        "GET /api/assets/img/thumbnail?size=preview&edited=false"
    );
}

#[test]
fn sync_only_writes_own_metadata_and_rejects_unsafe_values() {
    let payload =
        json!({"edits":{"exposure":1.25},"versions":[{"name":"初稿"}],"marks":{"rating":4}});
    let rows = json!([{"key":"unrelated","value":{}},{"key":"lumen-v1","value":payload}]);
    let (c, worker) = mock(vec![
        ok(json!([])),
        ok(rows.clone()),
        ok(rows),
        ok(json!([{"key":"lumen-v1","value":{"edits":{"__proto__":{}}}}])),
    ]);
    assert!(c.load_edits("id").unwrap().is_none());
    c.save_edits("id", &payload).unwrap();
    assert_eq!(c.load_edits("id").unwrap().unwrap(), payload);
    assert!(c.load_edits("id").is_err());
    assert!(c.save_edits("id", &json!({"versions":[false]})).is_err());
    let sent = worker.join().unwrap();
    assert_eq!(sent[1].route, "PUT /api/assets/id/metadata");
    assert_eq!(
        sent[1].json(),
        json!({"items":[{"key":"lumen-v1","value":payload}]})
    );
}

#[test]
fn favorite_and_rating_preserve_other_fields() {
    for (major, verb) in [(3, "PUT"), (4, "PATCH")] {
        let (c, worker) = mock(vec![version(major), ok(json!({})), ok(json!({}))]);
        c.favorite("id", false).unwrap();
        c.rating("id", 5).unwrap();
        assert!(c.rating("id", 8).is_err());
        let sent = worker.join().unwrap();
        assert_eq!(sent[1].route, format!("{verb} /api/assets/id"));
        assert_eq!(sent[1].json(), json!({"isFavorite":false}));
        assert_eq!(sent[2].json(), json!({"rating":5}));
    }
}

#[test]
fn upload_distinguishes_an_album_failure_from_a_failed_upload() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("edited.jpg");
    fs::write(&path, b"edited image bytes").unwrap();
    for (major, reason) in [(2, "duplicate"), (3, "no_permission")] {
        let (c, worker) = mock(vec![
            version(major),
            ok(json!({"id":"copy","status":"created"})),
            ok(json!([{"id":"copy","success":false,"error":reason}])),
        ]);
        let result = c
            .upload(
                &path,
                "album",
                Some("export.jpg"),
                Some("2025-01-01T00:00:00Z"),
            )
            .unwrap();
        assert_eq!(result["id"], "copy");
        assert_eq!(result["warning"].is_null(), reason == "duplicate");
        let reqs = worker.join().unwrap();
        assert_eq!(reqs[1].route, "POST /api/assets");
        let form = String::from_utf8_lossy(&reqs[1].data);
        assert!(form.contains("edited image bytes") && form.contains("2025-01-01T00:00:00Z"));
        assert!(form.contains("name=\"assetData\"") && form.contains("filename=\"export.jpg\""));
        assert_eq!(form.contains("name=\"deviceAssetId\""), major == 2);
        assert_eq!(reqs[2].route, "PUT /api/albums/album/assets");
        assert_eq!(reqs[2].json(), json!({"ids":["copy"]}));
    }
}

#[test]
fn timeline_search_excludes_archived_records_in_both_query_formats() {
    let (c, worker) = mock(vec![
        ok(json!({"assets":{"items":[],"nextPage":null}})),
        version(3),
        ok(json!({"assets":{"items":[],"nextCursor":null}})),
    ]);
    for raw in [false, true] {
        let page = c.search(1, 10, "", false, "", raw, &Narrow::default()).unwrap();
        assert_eq!(page["items"], json!([]));
    }
    let requests = worker.join().unwrap();
    assert_eq!(requests[0].json()["visibility"], "timeline");
    assert_eq!(requests[2].json()["filter"]["visibility"]["eq"], "timeline");
}

#[cfg(feature = "backup")]
mod backup {
    use super::*;

    const ORIGINAL: &[u8] = b"original NEF bytes";
    const NAME: &str = "DSC_0001.NEF";
    const REMOTE: &str = "/data/library/owner/2026/DSC_0001+1.nef";
    const DOWNLOAD: &str = "GET /api/assets/img/original?edited=false";

    fn local_path() -> String {
        let hash = format!("{:x}", Sha1::digest(ORIGINAL));
        format!("originals/{}/{hash}.nef", &hash[..2])
    }

    fn inventory() -> Vec<Reply> {
        let image = json!({
            "id": "img", "type": "IMAGE", "ownerId": "owner", "isTrashed": false,
            "originalFileName": NAME, "originalPath": REMOTE,
            "checksum": STANDARD.encode(Sha1::digest(ORIGINAL)),
            "exifInfo": {"fileSizeInByte": ORIGINAL.len()}
        });
        vec![
            ok(json!({"major": 3, "minor": 4, "patch": 2})),
            ok(json!({"id": "owner"})),
            ok(json!({"images": 1, "videos": 0})),
            ok(json!({"assets": {"items": [image], "nextCursor": null}})),
            ok(json!({"assets": {"items": [], "nextCursor": null}})),
        ]
    }

    #[test]
    fn saves_verified_original_and_records_both_remote_names() {
        let mut replies = inventory();
        replies.push(Reply(200, ORIGINAL.to_vec()));
        let (c, worker) = mock(replies);
        let tmp = tempfile::tempdir().unwrap();
        c.backup_run(tmp.path(), "backup").unwrap();
        let sent = worker.join().unwrap();
        assert_eq!(sent[3].json()["filter"]["type"]["eq"], "IMAGE");
        assert_eq!(sent[4].json()["filter"]["type"]["eq"], "VIDEO");
        assert_eq!(sent[5].route, DOWNLOAD);
        assert_eq!(fs::read(tmp.path().join(local_path())).unwrap(), ORIGINAL);

        let manifest = fs::read_dir(tmp.path().join("catalog"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| !path.to_string_lossy().ends_with(".result.json"))
            .unwrap();
        let rows: Vec<Value> = serde_json::from_slice(&fs::read(manifest).unwrap()).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["originalFileName"], NAME);
        assert_eq!(rows[0]["originalPath"], REMOTE);
        assert_eq!(rows[0]["checksum"], STANDARD.encode(Sha1::digest(ORIGINAL)));
        assert_eq!(rows[0]["local"], local_path());
    }

    #[test]
    fn checksum_failure_leaves_no_original_or_temporary_file() {
        let mut replies = inventory();
        let mut corrupt = ORIGINAL.to_vec();
        corrupt[0] ^= 1;
        // The initial response and its retry have the expected length but wrong content.
        replies.push(Reply(200, corrupt.clone()));
        replies.push(Reply(200, corrupt));
        let (c, worker) = mock(replies);
        let tmp = tempfile::tempdir().unwrap();
        assert!(c.backup_run(tmp.path(), "backup").is_err());
        let dest = tmp.path().join(local_path());
        assert!(!dest.exists());
        assert_eq!(dest.parent().unwrap().read_dir().unwrap().count(), 0);
        let sent = worker.join().unwrap();
        assert_eq!(sent[5].route, DOWNLOAD);
        assert_eq!(sent[6].route, DOWNLOAD);
    }

    #[test]
    fn reuses_verified_file_and_never_overwrites_a_conflicting_file() {
        for existing in [ORIGINAL, b"different contents".as_slice()] {
            let mut replies = inventory();
            // A final probe makes an unexpected download visible to the mock.
            replies.push(ok(json!({"assets": {"items": [], "nextPage": null}})));
            let (c, worker) = mock(replies);
            let tmp = tempfile::tempdir().unwrap();
            let dest = tmp.path().join(local_path());
            fs::create_dir_all(dest.parent().unwrap()).unwrap();
            fs::write(&dest, existing).unwrap();
            let result = c.backup_run(tmp.path(), "backup");
            assert_eq!(result.is_ok(), existing == ORIGINAL);
            assert_eq!(fs::read(&dest).unwrap(), existing);
            c.test().unwrap();
            assert_eq!(worker.join().unwrap()[5].route, "POST /api/search/metadata");
        }
    }
}
