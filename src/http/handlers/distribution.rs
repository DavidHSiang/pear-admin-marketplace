use laravel::storage::Bytes;
use laravel::{
    config::Section,
    http::{Method, Streamed},
    prelude::*,
};
use sha2::{Digest, Sha256};
use std::{fs::File, io::Read};
use tokio::sync::{Semaphore, SemaphorePermit};

use crate::{
    models::{User, access, snapshot, themes, withdrawal},
    release::{DRIVERS, MAX_PACKAGE},
};

#[derive(Clone, Section)]
struct Distribution {
    #[env("MARKET_TRACE", default = false)]
    trace: bool,
}

pub async fn index(request: Request) -> laravel::Result<Response> {
    let snapshot = match withdrawal::current().await {
        Ok(Some(snapshot)) => snapshot,
        Ok(None) => return Ok(unavailable(StatusCode::NOT_FOUND)),
        Err(error) => {
            laravel::report(error);
            return Ok(unavailable(StatusCode::SERVICE_UNAVAILABLE));
        }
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

pub async fn themes() -> laravel::Result<Response> {
    directory(true).await
}

pub async fn themes_v2() -> laravel::Result<Response> {
    directory(false).await
}

async fn directory(legacy: bool) -> laravel::Result<Response> {
    let catalog = match themes::directory(legacy).await {
        Ok(catalog) => catalog,
        Err(error) => {
            laravel::report(error);
            return Ok(unavailable(StatusCode::SERVICE_UNAVAILABLE));
        }
    };
    let size = catalog.len();
    Ok(catalog
        .with_header("content-type", "application/json; charset=utf-8")
        .with_header("content-length", size.to_string())
        .with_header("cache-control", "no-store"))
}

fn image(png: Vec<u8>) -> Response {
    Bytes::from(png)
        .with_header("content-type", "image/png")
        .with_header("cache-control", "no-store")
        .with_header("x-content-type-options", "nosniff")
}

pub async fn preview(Authenticated(user): Authenticated<User>, Params(id): Params<u64>) -> laravel::Result<Response> {
    Ok(image(themes::draft_preview(&user, id).await?))
}

pub async fn theme(request: Request) -> laravel::Result<Response> {
    let Some(path) = request.path().strip_prefix("/marketplace/") else {
        return Ok(unavailable(StatusCode::NOT_FOUND));
    };
    if path.ends_with(".png") {
        return Ok(match themes::published_preview(path).await? {
            Some(png) => image(png),
            None => unavailable(StatusCode::NOT_FOUND),
        });
    }
    let Some(name) = path.strip_prefix("themes/").filter(|name| name.ends_with(".zip")) else {
        return Ok(unavailable(StatusCode::NOT_FOUND));
    };
    serve(&request, path, name, true).await
}

pub async fn show(request: Request) -> laravel::Result<Response> {
    let Some((path, name)) = download_path(request.path()) else {
        return Ok(unavailable(StatusCode::NOT_FOUND));
    };
    serve(&request, path, name, false).await
}

async fn serve(request: &Request, path: &str, name: &str, theme: bool) -> laravel::Result<Response> {
    let Some(package) = snapshot::package(path).await? else {
        return Ok(unavailable(StatusCode::NOT_FOUND));
    };
    let verified = verified_package(package.size, &package.sha256).await;
    let count = request.method() == Method::GET && verified.is_some();
    let allowed = laravel::db::transaction(async |tx| {
        let enabled = withdrawal::download_allowed(tx, &package).await?
            && (!theme || themes::current_package(tx, package.id).await?);
        if enabled && count {
            crate::models::downloads::record(tx, package.id).await?;
        }
        Ok(enabled)
    })
    .await;
    match allowed {
        Ok(true) => (),
        Ok(false) => return Ok(unavailable(StatusCode::GONE)),
        Err(error) => {
            laravel::report(error);
            return Ok(unavailable(StatusCode::SERVICE_UNAVAILABLE));
        }
    }
    let Some(bytes) = verified else {
        return Ok(unavailable(StatusCode::SERVICE_UNAVAILABLE));
    };
    let size = package.size as usize;
    Ok(attachment(request, bytes, size, name))
}

pub async fn restricted(
    Authenticated(user): Authenticated<User>,
    Params((revision, driver)): Params<(u64, String)>,
    request: Request,
) -> laravel::Result<Response> {
    let Some(file) = access::download(&user, revision, &driver).await? else {
        return Ok(unavailable(StatusCode::NOT_FOUND));
    };
    let Some(bytes) = verified_package(file.size, &file.sha256).await else {
        return Ok(unavailable(StatusCode::SERVICE_UNAVAILABLE));
    };
    let name = format!("{}-{}.zip", file.plugin_key, file.sha256);
    let path = if driver == "universal" {
        themes::path(&file.plugin_key, &file.sha256)
    } else {
        format!("packages/{driver}/{name}")
    };
    // Recheck after reading the blob, in case access or the current release changed during I/O.
    let allowed = laravel::db::transaction(async |tx| {
        if !withdrawal::file_allowed(tx, &path, &file.sha256).await? {
            return Ok(false);
        }
        let actor = user.lock_verified(tx).await?;
        let current = access::download(&actor, revision, &driver).await?;
        Ok(current.is_some_and(|f| f.sha256 == file.sha256 && f.size == file.size))
    })
    .await;
    match allowed {
        Ok(true) => Ok(attachment(&request, bytes, file.size as usize, &name)),
        Ok(false) => Ok(unavailable(StatusCode::NOT_FOUND)),
        Err(error) => {
            laravel::report(error);
            Ok(unavailable(StatusCode::SERVICE_UNAVAILABLE))
        }
    }
}

fn attachment(request: &Request, bytes: Bytes, size: usize, name: &str) -> Response {
    let response = if request.method() == Method::HEAD {
        StatusCode::OK.into_response()
    } else {
        let trace =
            (request.path().starts_with("/marketplace/") && trace_get(request)).then(|| request.path().to_owned());
        stream_package(bytes, trace)
    };
    response
        .with_header("content-type", "application/zip")
        .with_header("content-length", size.to_string())
        .with_header("content-disposition", format!("attachment; filename=\"{name}\""))
        .with_header("x-content-type-options", "nosniff")
        .with_header("cache-control", "no-store")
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

// Every body slice retains the same reservation, including chunks queued for slow clients.
struct VerifiedBody {
    data: Vec<u8>,
    _permit: SemaphorePermit<'static>,
}

impl AsRef<[u8]> for VerifiedBody {
    fn as_ref(&self) -> &[u8] {
        &self.data
    }
}

async fn verified_package(size: i64, sha256: &str) -> Option<Bytes> {
    static BUFFER_BYTES: Semaphore = Semaphore::const_new(128 * 1024 * 1024);
    let size = usize::try_from(size).ok()?;
    if !(1..=MAX_PACKAGE).contains(&size) {
        return None;
    }
    let permit = BUFFER_BYTES.try_acquire_many(size as u32).ok()?;
    let path = snapshot::blob_path(sha256).ok()?;
    let expected = sha256.to_owned();
    tokio::task::spawn_blocking(move || {
        if !path.symlink_metadata().ok()?.is_file() {
            return None;
        }
        let mut file = File::open(path).ok()?;
        let metadata = file.metadata().ok()?;
        if !metadata.is_file() || metadata.len() != size as u64 {
            return None;
        }
        let mut data = vec![0; size];
        file.read_exact(&mut data).ok()?;
        if file.read(&mut [0]).ok()? != 0 || crate::release::sha256(&data) != expected {
            return None;
        }
        Some(Bytes::from_owner(VerifiedBody { data, _permit: permit }))
    })
    .await
    .ok()?
}

fn stream_package(mut bytes: Bytes, trace: Option<String>) -> Response {
    Streamed::channel(async move |sender| {
        let mut digest = trace.as_ref().map(|_| Sha256::new());
        let mut sent = 0;
        while !bytes.is_empty() {
            let chunk = bytes.split_to(bytes.len().min(64 * 1024));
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
