use std::{
    fs::{self, File},
    io::{Read, Write},
    path::Path,
    process::Command,
};

use laravel::{
    Error, db,
    http::UploadedFile,
    prelude::*,
    rate_limit::{self, Limit},
    task,
    validation::invalid,
};
use sha2::{Digest, Sha256};

use crate::{
    jobs::ValidateRevision,
    models::{
        User,
        revision::{self, PluginRevision, UploadedVariant},
    },
    release::{DRIVERS, MAX_PACKAGE},
};

pub mod versions {
    use super::*;

    #[laravel::input]
    #[validate(authenticated)]
    pub struct NewVersion {
        #[validate(required.message("请填写版本号。"), max_length(128).message("版本号请控制在 128 字以内。"))]
        version: String,
        #[validate(max_length(10000).message("更新说明请控制在 10000 字以内。"))]
        changelog: Option<String>,
    }

    pub async fn store(
        Authenticated(user): Authenticated<User>,
        Params(plugin_id): Params<u64>,
        request: Request,
    ) -> laravel::Result<Redirect> {
        let plugin = revision::owned_plugin(&user, plugin_id).await?;
        let form: NewVersion = request.validate().await?;
        if form
            .version
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
        {
            invalid!(version => "版本号必须为单行文本。");
        }
        if plugin.kind == "theme" && (form.version.len() > 64 || semver::Version::parse(&form.version).is_err()) {
            invalid!(version => "请使用语义化版本号，例如 1.0.0。");
        }
        if plugin.plugin_key == "photo"
            && !semver::Version::parse(&form.version).is_ok_and(|version| version >= semver::Version::new(3, 0, 0))
        {
            invalid!(version => "独立图库请使用 3.0.0 或更高的语义化版本号。");
        }
        let changelog = form.changelog.unwrap_or_default();
        validate_changelog(&changelog)?;
        revision::new_version(&user, plugin_id, &form.version, &changelog).await?;
        Ok(workspace(plugin_id))
    }
}

pub mod submissions {
    use super::*;

    pub async fn store(
        Authenticated(user): Authenticated<User>,
        Params((plugin_id, version_id, revision_id)): Params<(u64, u64, u64)>,
    ) -> laravel::Result<Redirect> {
        revision::submit(&user, plugin_id, version_id, revision_id).await?;
        Ok(workspace(plugin_id))
    }
}

pub mod retries {
    use super::*;

    pub async fn store(
        Authenticated(user): Authenticated<User>,
        Params((plugin_id, version_id, revision_id)): Params<(u64, u64, u64)>,
    ) -> laravel::Result<Redirect> {
        let pending = revision::retry(&user, plugin_id, version_id, revision_id).await?;
        dispatch(pending).await;
        Ok(workspace(plugin_id))
    }
}

fn workspace(plugin_id: u64) -> Redirect {
    Redirect::to(format!("/developer/plugins/{plugin_id}"))
}

fn validate_changelog(text: &str) -> laravel::Result<()> {
    if text.contains('\0') {
        invalid!(changelog => "更新说明包含无效字符。");
    }
    Ok(())
}

#[laravel::input]
#[validate(authenticated)]
pub struct RevisionInput {
    #[validate(required)]
    revision_id: u64,
    #[validate(max_length(10000).message("更新说明请控制在 10000 字以内。"))]
    changelog: Option<String>,
    driver: Option<String>,
    #[validate(max_length(21).message("保留的驱动无效。"))]
    keep: Option<String>,
    private_key: Option<String>,
    #[validate(max_length(2000).message("适配说明请控制在 2000 字以内。"))]
    notes: Option<String>,
    #[validate(max_kilobytes(65536).message("文件超过 64 MiB，请重新选择。"))]
    package: Option<UploadedFile>,
}

pub async fn store(
    Authenticated(user): Authenticated<User>,
    Params((plugin_id, version_id)): Params<(u64, u64)>,
    request: Request,
) -> laravel::Result<Redirect> {
    let version = revision::ensure_editable(&user, plugin_id, version_id).await?;
    let form: RevisionInput = request.validate().await?;
    if version.published_revision_id.is_some() || version.head_revision_id != Some(form.revision_id) {
        invalid!(revision_id => "当前修订已变更或已发布，请刷新后核对。");
    }
    let changelog = form.changelog.unwrap_or_default();
    validate_changelog(&changelog)?;
    if form.private_key.is_some() {
        invalid!(private_key => "请按数据库选择保留的包。");
    }
    let keep: Vec<_> = form
        .keep
        .as_deref()
        .filter(|s| !s.is_empty())
        .into_iter()
        .flat_map(|s| s.split(','))
        .collect();
    if keep
        .iter()
        .any(|driver| *driver != "universal" && !DRIVERS.contains(driver))
    {
        invalid!(keep => "请选择有效的数据库。");
    }
    let upload = match (form.driver, form.package) {
        (Some(driver), Some(package)) => {
            Some(save_upload(user.id, driver, package, form.notes.unwrap_or_default()).await?)
        }
        (Some(_), None) => invalid!(package => "请选择插件包。"),
        (None, Some(_)) => invalid!(driver => "请选择数据库。"),
        (None, None) if form.notes.is_some() => invalid!(notes => "适配说明必须与插件包一同提交。"),
        (None, None) => None,
    };
    let saved = revision::append(
        &user,
        plugin_id,
        version_id,
        form.revision_id,
        &changelog,
        &keep,
        upload.as_ref(),
    )
    .await;
    match saved {
        Ok(next) if next.state == "pending" => dispatch(next).await,
        Ok(_) => (),
        Err(error) => {
            if let Some(upload) = upload {
                discard_unreferenced(&upload.private_key).await;
            }
            return Err(error);
        }
    }
    Ok(workspace(plugin_id))
}

async fn dispatch(revision: PluginRevision) {
    let revision_id = revision.id;
    let job = ValidateRevision {
        revision_id,
        variant_set_sha256: revision.variant_set_sha256,
        dispatch_generation: revision.dispatch_generation,
    };
    if job.dispatch().await.is_err() {
        tracing::warn!(revision_id, "稿件已保存，校验任务等待补派");
    }
}

async fn save_upload(
    user_id: u64,
    driver: String,
    package: UploadedFile,
    notes: String,
) -> laravel::Result<UploadedVariant> {
    if driver == "universal" && package.size() > 8388608 {
        invalid!(package => "主题包不能超过 8 MiB。");
    }
    if driver != "universal" && !DRIVERS.contains(&driver.as_str()) {
        invalid!(driver => "请选择 PostgreSQL、MySQL 或 SQLite。");
    }
    if notes.contains('\0') {
        invalid!(notes => "适配说明包含无效字符。");
    }
    if !(1..=MAX_PACKAGE as u64).contains(&package.size()) {
        invalid!(package => "请选择非空且不超过 64 MiB 的插件包。");
    }
    rate_limit::attempt(&format!("plugin-upload:{user_id}"), Limit::per_minute(20)).await??;
    let result = task::spawn_blocking(move || quarantine(driver, package, notes)).await?;
    match result {
        Ok(upload) => Ok(upload),
        Err(error) => {
            laravel::report(error);
            invalid!(package => "暂时无法保存插件包，请稍后重试。");
        }
    }
}

fn quarantine(driver: String, package: UploadedFile, notes: String) -> laravel::Result<UploadedVariant> {
    let private_key = laravel::str::random(48);
    let path = revision::quarantine_path(&private_key)?;
    let dir = path.parent().ok_or_else(|| Error::msg("缺少隔离目录"))?;
    fs::create_dir_all(dir)?;
    let path = revision::quarantine_path(&private_key)?;
    check_capacity(dir, package.size())?;
    let mut output = File::options();
    output.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        output.mode(0o600);
    }
    let mut dest = output.open(&path)?;
    let saved = (|| -> laravel::Result<_> {
        let (size, sha256) = copy_package(File::open(package.path())?, &mut dest)?;
        dest.sync_all()?;
        if size != package.size() {
            return Err(Error::msg("插件包读取不完整"));
        }
        verify_saved(&path, size, &sha256)?;
        Ok(UploadedVariant {
            driver,
            private_key,
            size: size as i64,
            sha256,
            notes,
        })
    })();
    if saved.is_err() {
        let _ = fs::remove_file(path);
    }
    saved
}

fn verify_saved(path: &Path, size: u64, sha256: &str) -> laravel::Result<()> {
    if !path.symlink_metadata()?.is_file() {
        return Err(Error::msg("私有附件必须是普通文件"));
    }
    let (actual_size, digest) = copy_package(File::open(path)?, std::io::sink())?;
    if actual_size != size || digest != sha256 {
        return Err(Error::msg("私有附件回读校验失败"));
    }
    Ok(())
}

fn check_capacity(dir: &Path, size: u64) -> laravel::Result<()> {
    let disk = Command::new("/bin/df")
        .args(["-Pk", "."])
        .current_dir(dir)
        .env_clear()
        .env("LC_ALL", "C")
        .output()?;
    let available_kib = std::str::from_utf8(&disk.stdout)?
        .lines()
        .nth(1)
        .and_then(|line| line.split_whitespace().nth(3))
        .and_then(|s| s.parse::<u64>().ok());
    if !disk.status.success() || available_kib.is_none_or(|free| free < size.div_ceil(1024) + 65536) {
        return Err(Error::msg("私有卷空间不足或无法读取空间信息"));
    }
    Ok(())
}

fn copy_package(mut src: impl Read, mut dest: impl Write) -> laravel::Result<(u64, String)> {
    let mut total = 0;
    let mut digest = Sha256::new();
    let mut buffer = [0; 65536];
    loop {
        let n = src.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        total += n;
        if total > MAX_PACKAGE {
            return Err(Error::msg("插件包超过 64 MiB"));
        }
        digest.update(&buffer[..n]);
        dest.write_all(&buffer[..n])?;
    }
    Ok((total as u64, hex::encode(digest.finalize())))
}

async fn discard_unreferenced(key: &str) {
    // A lost commit acknowledgement can leave a committed attachment behind.
    let referenced = db::query!("SELECT EXISTS(SELECT 1 FROM revision_variants WHERE private_key={key})")
        .use_write_connection()
        .scalar::<bool>()
        .await;
    if matches!(referenced, Ok(Some(false)))
        && let Ok(path) = revision::quarantine_path(key)
    {
        let _ = tokio::fs::remove_file(path).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changed_truncated_or_missing_readback_fails() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("upload");
        let digest = crate::release::sha256(b"data");
        assert!(verify_saved(&path, 4, &digest).is_err());
        for bytes in ["d", "date"] {
            fs::write(&path, bytes).unwrap();
            assert!(verify_saved(&path, 4, &digest).is_err());
        }
        fs::write(&path, b"data").unwrap();
        verify_saved(&path, 4, &digest).unwrap();
    }

    #[test]
    fn a_short_write_never_produces_a_digest() {
        let mut target = [0u8; 3];
        assert!(copy_package(&b"data"[..], &mut target[..]).is_err());
    }
}
