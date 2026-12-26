use laravel::{
    config::Section,
    http::{Method, Streamed},
    prelude::*,
};
use sha2::{Digest, Sha256};
use tokio::{fs::File, io::AsyncReadExt};

use crate::{models::snapshot, release::DRIVERS};

#[derive(Clone, Section)]
struct Distribution {
    #[env("MARKET_TRACE", default = false)]
    trace: bool,
}

pub async fn index(request: Request) -> laravel::Result<Response> {
    let Some(snapshot) = snapshot::current().await? else {
        return Ok(unavailable(StatusCode::NOT_FOUND));
    };
    let bytes = snapshot.catalog.len();
    if trace_get(&request) {
        record(request.path(), bytes, &Sha256::digest(snapshot.catalog.as_bytes()));
    }
    Ok(snapshot
        .catalog
        .with_header("content-type", "application/json; charset=utf-8")
        .with_header("content-length", bytes.to_string())
        .with_header("cache-control", "no-store"))
}

pub async fn show(request: Request) -> laravel::Result<Response> {
    let Some((path, name)) = download_path(request.path()) else {
        return Ok(unavailable(StatusCode::NOT_FOUND));
    };
    let Some(package) = snapshot::package(path).await? else {
        return Ok(unavailable(StatusCode::NOT_FOUND));
    };
    let Some(file) = open_package(&package).await else {
        return Ok(unavailable(StatusCode::SERVICE_UNAVAILABLE));
    };
    let size = package.size as usize;
    let response = if request.method() == Method::HEAD {
        StatusCode::OK.into_response()
    } else {
        let trace = trace_get(&request).then(|| request.path().to_owned());
        stream_package(file, size, trace)
    };
    Ok(response
        .with_header("content-type", "application/zip")
        .with_header("content-length", size.to_string())
        .with_header("content-disposition", format!("attachment; filename=\"{name}\""))
        .with_header("x-content-type-options", "nosniff")
        .with_header("cache-control", "no-store"))
}

fn download_path(url: &str) -> Option<(&str, &str)> {
    let path = url.strip_prefix("/marketplace/")?;
    let file = path.strip_prefix("packages/")?;
    let name = if let Some((driver, name)) = file.split_once('/') {
        if !DRIVERS.contains(&driver) {
            return None;
        }
        name
    } else if file == "marketplace-1.0.0.zip" {
        file
    } else {
        return None;
    };
    if name.starts_with('.')
        || !name.ends_with(".zip")
        || !name.bytes().all(|c| c.is_ascii_alphanumeric() || b"._+-".contains(&c))
    {
        return None;
    }
    Some((path, name))
}

async fn open_package(package: &snapshot::Package) -> Option<File> {
    let path = snapshot::blob_path(&package.sha256).ok()?;
    if !tokio::fs::symlink_metadata(&path).await.ok()?.is_file() {
        return None;
    }
    let file = File::open(path).await.ok()?;
    let meta = file.metadata().await.ok()?;
    (meta.is_file() && meta.len() == package.size as u64).then_some(file)
}

fn stream_package(mut file: File, size: usize, trace: Option<String>) -> Response {
    Streamed::channel(async move |sender| {
        let mut digest = trace.as_ref().map(|_| Sha256::new());
        let mut sent = 0;
        while sent < size {
            let mut chunk = vec![0; (size - sent).min(64 * 1024)];
            file.read_exact(&mut chunk).await?;
            if let Some(hash) = &mut digest {
                hash.update(&chunk);
            }
            let len = chunk.len();
            sender.send(chunk).await?;
            sent += len;
        }
        if let (Some(path), Some(hash)) = (trace, digest) {
            record(&path, sent, &hash.finalize());
        }
        Ok(())
    })
    .into_response()
}

fn unavailable(status: StatusCode) -> Response {
    status.with_header("cache-control", "no-store")
}

fn trace_get(request: &Request) -> bool {
    request.method() == Method::GET
        && laravel::config().app.env.as_str() == "testing"
        && laravel::config().section::<Distribution>().trace
}

fn record(path: &str, bytes: usize, digest: &[u8]) {
    let event = serde_json::json!({"path":path,"status":200,"bytes":bytes,"sha256":hex::encode(digest)});
    eprintln!("MARKET_GET {event}");
}
