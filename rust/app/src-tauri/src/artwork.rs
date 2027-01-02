//! Serves saved pictures to the window as `artwork://localhost/<file>`.

use std::path::Path;

use tauri::http::{Request, Response, StatusCode, header};
use tauri::{Manager, Runtime, UriSchemeContext, UriSchemeResponder};

use crate::library::Library;

pub fn respond<R: Runtime>(
    context: UriSchemeContext<'_, R>,
    request: Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    let app = context.app_handle().clone();
    // Reading files here would hold up the window.
    tauri::async_runtime::spawn_blocking(move || {
        let folder = app.state::<Library>().artwork_folder().to_owned();
        responder.respond(find(&folder, request.uri().path().trim_start_matches('/')));
    });
}

fn find(folder: &Path, name: &str) -> Response<Vec<u8>> {
    let picture = content_type(name).and_then(|kind| {
        let data = std::fs::read(folder.join(name)).ok()?;
        Some((kind, data))
    });
    let mut response = Response::new(Vec::new());
    match picture {
        Some((kind, data)) => {
            let headers = response.headers_mut();
            headers.insert(header::CONTENT_TYPE, header::HeaderValue::from_static(kind));
            // A file's name is made from its content, so it never changes.
            headers.insert(
                header::CACHE_CONTROL,
                header::HeaderValue::from_static("max-age=31536000, immutable"),
            );
            // The window takes its colours from the covers.
            headers.insert(
                header::ACCESS_CONTROL_ALLOW_ORIGIN,
                header::HeaderValue::from_static("*"),
            );
            *response.body_mut() = data;
        }
        None => *response.status_mut() = StatusCode::NOT_FOUND,
    }
    response
}

/// Accepts only names that the scanner makes, so that no other file can be read.
fn content_type(name: &str) -> Option<&'static str> {
    let (hash, extension) = name.split_once('.')?;
    if hash.len() != 32 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    match extension {
        "jpg" => Some("image/jpeg"),
        "png" => Some("image/png"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_saved_pictures_are_served() {
        let folder = tempfile::tempdir().expect("a folder");
        let name = format!("{}.png", "0a".repeat(16));
        std::fs::write(folder.path().join(&name), "picture").expect("saved");
        std::fs::write(folder.path().join("secret.txt"), "secret").expect("saved");

        let found = find(folder.path(), &name);
        assert_eq!(found.status(), StatusCode::OK);
        assert_eq!(found.body(), b"picture");
        for wrong in [
            "",
            "secret.txt",
            "../secret.txt",
            "..%2Fsecret.txt",
            "/etc/passwd",
        ] {
            let answer = find(folder.path(), wrong);
            assert_eq!(answer.status(), StatusCode::NOT_FOUND, "{wrong}");
        }
    }
}
