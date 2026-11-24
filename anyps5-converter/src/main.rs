use anyps5_launcher::converter::{job, libraries};
use serde_json::{json, Value};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::rc::Rc;
use std::sync::Arc;
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::WindowBuilder;
use wry::http::{header::CONTENT_TYPE, Request, Response, StatusCode};
use wry::{DragDropEvent, WebViewBuilder};

const ORIGIN: &str = "anyps5://localhost/";
const SITE_PAGES: [&str; 2] = ["progress.html", "history.html"];

const UI: [(&str, &[u8], &str); 7] = [
    ("index.html", include_bytes!("../ui/index.html"), "text/html; charset=utf-8"),
    ("app.css", include_bytes!("../ui/app.css"), "text/css; charset=utf-8"),
    ("app.mjs", include_bytes!("../ui/app.mjs"), "text/javascript; charset=utf-8"),
    ("i18n.mjs", include_bytes!("../ui/i18n.mjs"), "text/javascript; charset=utf-8"),
    ("batch.mjs", include_bytes!("../ui/batch.mjs"), "text/javascript; charset=utf-8"),
    ("output-directory.mjs", include_bytes!("../ui/output-directory.mjs"), "text/javascript; charset=utf-8"),
    ("failure-report.mjs", include_bytes!("../ui/failure-report.mjs"), "text/javascript; charset=utf-8"),
];

enum UserEvent {
    Eval(String),
}

fn respond(status: u16, kind: &str, body: Vec<u8>) -> Response<Cow<'static, [u8]>> {
    Response::builder()
        .status(StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR))
        .header(CONTENT_TYPE, kind)
        .header("Cache-Control", "no-store")
        .body(Cow::Owned(body))
        .unwrap()
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let decoded = (bytes[index] == b'%' && index + 2 < bytes.len())
            .then(|| std::str::from_utf8(&bytes[index + 1..index + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()))
            .flatten();
        match decoded {
            Some(byte) => {
                out.push(byte);
                index += 3;
            }
            None => {
                out.push(bytes[index]);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn output_file(query: Option<&str>) -> Option<PathBuf> {
    let raw = query?.split('&').find_map(|pair| pair.strip_prefix("path="))?;
    let file = PathBuf::from(percent_decode(raw));
    let temp = fs::canonicalize(std::env::temp_dir()).ok()?;
    let parent = fs::canonicalize(file.parent()?).ok()?;
    let name = file.file_name()?.to_string_lossy();
    (parent == temp && name.starts_with("anyps5-") && name.ends_with(".zip")).then_some(file)
}

fn serve(request: Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let path = request.uri().path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    if path == "release.json" {
        return match libraries::fetch_release() {
            Ok((status, body)) => respond(status, "application/json", body),
            Err(_) => respond(502, "text/plain", b"release information unreachable".to_vec()),
        };
    }
    if path == "__output" {
        if let Some(file) = output_file(request.uri().query()) {
            if let Ok(bytes) = fs::read(&file) {
                let _ = fs::remove_file(&file);
                return respond(200, "application/zip", bytes);
            }
        }
        return respond(404, "text/plain", b"not found".to_vec());
    }
    match UI.iter().find(|(name, _, _)| *name == path) {
        Some((_, bytes, kind)) => respond(200, kind, bytes.to_vec()),
        None => respond(404, "text/plain", b"not found".to_vec()),
    }
}

fn open_external(url: &str) {
    if url.starts_with("https://") || url.starts_with("http://") {
        let _ = Command::new("open").arg(url).spawn();
    }
}

fn reply(proxy: &EventLoopProxy<UserEvent>, id: u64, result: Result<Value, String>) {
    let script = match result {
        Ok(value) => format!("window.__anyps5Reply({id}, true, {value})"),
        Err(message) => format!("window.__anyps5Reply({id}, false, {})", json!({ "message": message })),
    };
    let _ = proxy.send_event(UserEvent::Eval(script));
}

fn named(path: PathBuf) -> Value {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    json!({ "path": path.to_string_lossy(), "name": name })
}

fn native_call(method: &str, args: &Value) -> Result<Value, String> {
    let path = || args["path"].as_str().map(PathBuf::from).ok_or_else(|| "missing path".to_string());
    match method {
        "pickZips" => Ok(rfd::FileDialog::new()
            .add_filter("ZIP archive", &["zip"])
            .pick_files()
            .map(|files| Value::Array(files.into_iter().map(named).collect()))
            .unwrap_or(Value::Null)),
        "pickFolder" => Ok(rfd::FileDialog::new().pick_folder().map(named).unwrap_or(Value::Null)),
        "pickDirectory" => Ok(rfd::FileDialog::new().pick_folder().map(|p| json!(p.to_string_lossy())).unwrap_or(Value::Null)),
        "saveZip" => {
            let mut dialog = rfd::FileDialog::new().add_filter("ZIP archive", &["zip"]);
            if let Some(name) = args["suggestedName"].as_str() {
                dialog = dialog.set_file_name(name);
            }
            Ok(dialog.save_file().map(|p| json!(p.to_string_lossy())).unwrap_or(Value::Null))
        }
        "exists" => Ok(json!(path()?.exists())),
        "mkdir" => fs::create_dir(path()?).map(|_| Value::Null).map_err(|e| e.to_string()),
        "remove" => {
            let path = path()?;
            let result = if args["recursive"].as_bool() == Some(true) { fs::remove_dir_all(&path) } else { fs::remove_dir(&path) };
            result.map(|_| Value::Null).map_err(|e| e.to_string())
        }
        "discardFile" => {
            let path = path()?;
            let _ = fs::remove_file(path.with_extension("zip.partial"));
            match fs::remove_file(&path) {
                Ok(()) => Ok(Value::Null),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Value::Null),
                Err(error) => Err(error.to_string()),
            }
        }
        _ => Err(format!("unknown call {method}")),
    }
}

fn main() -> wry::Result<()> {
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title("AnyPS5 · Converter")
        .with_inner_size(LogicalSize::new(1180.0, 860.0))
        .with_min_inner_size(LogicalSize::new(420.0, 520.0))
        .build(&event_loop)
        .expect("window");

    let workers: Rc<RefCell<HashMap<u64, job::WorkerHandle>>> = Rc::new(RefCell::new(HashMap::new()));
    let ipc_proxy = event_loop.create_proxy();
    let ipc_workers = workers.clone();
    let drop_proxy = event_loop.create_proxy();

    let webview = WebViewBuilder::new()
        .with_initialization_script(include_str!("../ui/bridge.js"))
        .with_asynchronous_custom_protocol("anyps5".into(), |_id, request, responder| {
            std::thread::spawn(move || responder.respond(serve(request)));
        })
        .with_url(format!("{ORIGIN}index.html"))
        .with_navigation_handler(|url| {
            if let Some(rest) = url.strip_prefix(ORIGIN) {
                let page = rest.split(['?', '#']).next().unwrap_or("");
                if SITE_PAGES.contains(&page) {
                    open_external(&format!("{}{page}", libraries::SITE));
                    return false;
                }
                return true;
            }
            open_external(&url);
            false
        })
        .with_drag_drop_handler(move |event| {
            if let DragDropEvent::Drop { paths, .. } = event {
                let items: Vec<Value> = paths.into_iter().map(named).collect();
                let _ = drop_proxy.send_event(UserEvent::Eval(format!("window.__anyps5Drop({})", Value::Array(items))));
            }
            true
        })
        .with_ipc_handler(move |request: Request<String>| {
            let Ok(message) = serde_json::from_str::<Value>(request.body()) else { return };
            let gen = message["gen"].as_u64().unwrap_or(0);
            match message["kind"].as_str() {
                Some("spawn") => {
                    let proxy = ipc_proxy.clone();
                    let emit: job::Emit = Arc::new(move |event: Value| {
                        let _ = proxy.send_event(UserEvent::Eval(format!("window.__anyps5Event({gen}, {event})")));
                    });
                    ipc_workers.borrow_mut().insert(gen, job::spawn(emit));
                }
                Some("post") => {
                    if let Some(worker) = ipc_workers.borrow().get(&gen) {
                        worker.post(message["data"].clone());
                    }
                }
                Some("terminate") => {
                    if let Some(worker) = ipc_workers.borrow_mut().remove(&gen) {
                        worker.terminate();
                    }
                }
                Some("call") => {
                    let id = message["id"].as_u64().unwrap_or(0);
                    let method = message["method"].as_str().unwrap_or_default();
                    reply(&ipc_proxy, id, native_call(method, &message["args"]));
                }
                _ => {}
            }
        })
        .build(&window)?;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(UserEvent::Eval(script)) => {
                let _ = webview.evaluate_script(&script);
            }
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                for (_, worker) in workers.borrow_mut().drain() {
                    worker.terminate();
                }
                *control_flow = ControlFlow::Exit;
            }
            _ => {}
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_decoding() {
        assert_eq!(percent_decode("%2Fa%20b"), "/a b");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%zz"), "%zz");
    }

    #[test]
    fn output_file_only_serves_temp_zips() {
        let temp = std::env::temp_dir();
        let good = temp.join("anyps5-1-2.zip");
        fs::write(&good, b"x").unwrap();
        let query = format!("path={}", good.to_string_lossy());
        assert!(output_file(Some(&query)).is_some());
        assert!(output_file(Some("path=/etc/passwd")).is_none());
        assert!(output_file(Some(&format!("path={}", temp.join("other.zip").to_string_lossy()))).is_none());
        let _ = fs::remove_file(good);
    }
}
