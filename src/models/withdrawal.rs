use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};

use laravel::{Error, config::Section, db, task};
use serde::{Deserialize, Serialize};

use crate::{models::snapshot, release};

#[derive(Clone, Section)]
struct DisableStorage {
    #[env("MARKET_DISABLE_DIR", default = "")]
    root: String,
}

fn directory() -> laravel::Result<PathBuf> {
    let root = laravel::config().section::<DisableStorage>().root.clone();
    if root.is_empty() {
        if laravel::config().app.env.as_str() == "testing" {
            return Ok(snapshot::storage_root().join("disable-ledger"));
        }
        return Err(Error::msg("请配置独立于私有包备份的 MARKET_DISABLE_DIR"));
    }
    let path = PathBuf::from(root);
    if !path.is_absolute() || path.is_symlink() {
        return Err(Error::msg("禁用记录目录必须为独立绝对路径"));
    }
    let actual = path.canonicalize()?;
    let storage = snapshot::storage_root().canonicalize()?;
    let cwd = std::env::current_dir()?;
    if actual.starts_with(&storage)
        || storage.starts_with(&actual)
        || actual.starts_with(cwd.join("public"))
        || actual.starts_with(cwd.join("storage/app/public"))
    {
        return Err(Error::msg("禁用记录不得混入私有卷或公开目录"));
    }
    Ok(actual)
}

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Head {
    sequence: u64,
    sha256: String,
}

impl Head {
    fn empty() -> Self {
        Self {
            sequence: 0,
            sha256: release::sha256(b"pear-admin-disables-v1"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Decision {
    mode: String,
    path: String,
    paths: Vec<String>,
    hash: Option<String>,
    actor_id: u64,
    actor: String,
    reason: String,
    revision_id: Option<u64>,
    generation: u64,
    at: String,
}

#[derive(db::FromRow, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Entry {
    sequence: u64,
    previous_sha256: String,
    sha256: String,
    payload: db::Json<Decision>,
}

impl Entry {
    fn new(previous: Head, decision: Decision) -> laravel::Result<Self> {
        let sequence = previous.sequence + 1;
        let previous_sha256 = previous.sha256;
        let digest = serde_json::to_vec(&(sequence, &previous_sha256, &decision))?;
        Ok(Self {
            sequence,
            previous_sha256,
            sha256: release::sha256(&digest),
            payload: db::Json(decision),
        })
    }

    fn head(&self) -> Head {
        Head {
            sequence: self.sequence,
            sha256: self.sha256.clone(),
        }
    }
}

fn read_file<T: serde::de::DeserializeOwned>(path: &Path) -> laravel::Result<T> {
    if !path.symlink_metadata()?.is_file() {
        return Err(Error::msg("禁用凭据不是普通文件"));
    }
    Ok(serde_json::from_reader(std::io::BufReader::new(File::open(path)?))?)
}

fn persist(dir: &Path, name: &str, value: &impl Serialize, replace: bool) -> laravel::Result<()> {
    let path = dir.join(name);
    let tmp = dir.join(format!(".{}.tmp", laravel::str::random(40)));
    let mut options = File::options();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut handle = options.open(&tmp)?;
    let result = (|| -> laravel::Result<()> {
        handle.write_all(&serde_json::to_vec(value)?)?;
        handle.sync_all()?;
        if replace {
            fs::rename(&tmp, &path)?;
        } else {
            fs::hard_link(&tmp, &path)?;
        }
        File::open(dir)?.sync_all()?;
        Ok(())
    })();
    let _ = fs::remove_file(&tmp);
    result
}

fn entry_name(sequence: u64) -> String {
    format!("event-{sequence:020}.json")
}

fn trusted_entries() -> laravel::Result<Vec<Entry>> {
    let dir = directory()?;
    let head: Head = read_file(&dir.join("head.json"))?;
    let mut previous = Head::empty();
    let mut entries = Vec::new();
    for sequence in 1..=head.sequence {
        let entry: Entry = read_file(&dir.join(entry_name(sequence)))?;
        if entry != Entry::new(previous, entry.payload.0.clone())? {
            return Err(Error::msg("禁用记录断序或摘要不符"));
        }
        previous = entry.head();
        entries.push(entry);
    }
    if previous != head || dir.join(entry_name(head.sequence + 1)).try_exists()? {
        return Err(Error::msg("独立禁用水位与记录不符"));
    }
    Ok(entries)
}

pub async fn initialize(tx: &mut db::Transaction<'_>) -> laravel::Result<()> {
    let fresh = db::query!(
        tx,
        "SELECT NOT EXISTS(SELECT FROM snapshots) AND NOT EXISTS(SELECT FROM disable_events)"
    )
    .scalar::<bool>()
    .await?;
    if fresh == Some(true) {
        task::spawn_blocking(|| -> laravel::Result<()> {
            let root = laravel::config().section::<DisableStorage>().root.clone();
            if !root.is_empty() && Path::new(&root).is_absolute() {
                fs::create_dir_all(root)?;
            }
            let dir = directory()?;
            fs::create_dir_all(&dir)?;
            if !dir.join("head.json").try_exists()? {
                if fs::read_dir(&dir)?.next().is_some() {
                    return Err(Error::msg("禁用记录目录非空但缺少水位，必须核对后恢复"));
                }
                persist(&dir, "head.json", &Head::empty(), false)?;
            }
            Ok(())
        })
        .await??;
    }
    verify(tx).await
}

async fn registered(tx: &mut db::Transaction<'_>) -> laravel::Result<Vec<Entry>> {
    let entries = db::query!(
        tx,
        "SELECT sequence,previous_sha256,sha256,payload FROM disable_events ORDER BY sequence"
    )
    .select_as::<Entry>()
    .await?;
    let mut paths = BTreeMap::new();
    let mut hashes = BTreeMap::new();
    for entry in &entries {
        for path in &entry.payload.paths {
            paths.entry(path.clone()).or_insert(entry.sequence);
        }
        if let Some(hash) = &entry.payload.hash {
            hashes.entry(hash.clone()).or_insert(entry.sequence);
        }
    }
    let disabled = db::query!(tx, "SELECT path,sequence FROM disabled_paths")
        .select_as::<(String, u64)>()
        .await?;
    let blocked = db::query!(tx, "SELECT sha256,sequence FROM disabled_hashes")
        .select_as::<(String, u64)>()
        .await?;
    if paths != disabled.into_iter().collect() || hashes != blocked.into_iter().collect() {
        return Err(Error::msg("禁用索引与禁用记录不符"));
    }
    Ok(entries)
}

pub async fn verify(tx: &mut db::Transaction<'_>) -> laravel::Result<()> {
    let trusted = task::spawn_blocking(trusted_entries).await??;
    if registered(tx).await? != trusted {
        return Err(Error::msg("数据库和独立禁用记录不一致，请停止分发并执行核对"));
    }
    Ok(())
}

async fn register(tx: &mut db::Transaction<'_>, entry: &Entry) -> laravel::Result<()> {
    let sequence = entry.sequence;
    let previous = &entry.previous_sha256;
    let digest = &entry.sha256;
    let data = &entry.payload;
    db::query!(tx,
        "INSERT INTO disable_events(sequence,previous_sha256,sha256,payload) VALUES ({sequence},{previous},{digest},{data})"
    ).insert().await?;
    for path in &entry.payload.paths {
        db::query!(
            tx,
            "INSERT INTO disabled_paths(path,sequence) VALUES ({path},{sequence}) ON CONFLICT DO NOTHING"
        )
        .insert()
        .await?;
    }
    if let Some(hash) = &entry.payload.hash {
        db::query!(
            tx,
            "INSERT INTO disabled_hashes(sha256,sequence) VALUES ({hash},{sequence}) ON CONFLICT DO NOTHING"
        )
        .insert()
        .await?;
    }
    Ok(())
}

// Recovery only advances a verified database prefix. Never copy a backup's watermark over the live one.
pub async fn replay(tx: &mut db::Transaction<'_>) -> laravel::Result<u64> {
    let trusted = task::spawn_blocking(trusted_entries).await??;
    let saved = registered(tx).await?;
    if !trusted.starts_with(&saved) {
        return Err(Error::msg("当前禁用记录不连续，拒绝回退水位"));
    }
    for entry in &trusted[saved.len()..] {
        register(tx, entry).await?;
    }
    verify(tx).await?;
    Ok(trusted.len() as u64)
}

pub async fn current() -> laravel::Result<Option<snapshot::Snapshot>> {
    db::transaction(async |tx| {
        let current = db::query!(
            tx,
            "SELECT s.* FROM current_snapshot c JOIN snapshots s ON s.id=c.snapshot_id WHERE c.id=1 FOR SHARE OF c"
        )
        .select_one_as::<snapshot::Snapshot>()
        .await?;
        if current.is_some() {
            verify(tx).await?;
        }
        Ok(current)
    })
    .await
}

pub async fn download_allowed(tx: &mut db::Transaction<'_>, package: &snapshot::Package) -> laravel::Result<bool> {
    db::query!(
        tx,
        "SELECT id FROM current_snapshot WHERE id=1 AND snapshot_id IS NOT NULL FOR SHARE"
    )
    .scalar::<i32>()
    .await?
    .ok_or_else(|| Error::msg("缺少上线指针"))?;
    verify(tx).await?;
    let path = &package.path;
    let hash = &package.sha256;
    Ok(db::query!(
        tx,
        "SELECT NOT EXISTS(SELECT FROM disabled_paths WHERE path={path})
         AND NOT EXISTS(SELECT FROM disabled_hashes WHERE sha256={hash})"
    )
    .scalar::<bool>()
    .await?
        == Some(true))
}
