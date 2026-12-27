use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};

use laravel::{Error, config::Section, db, task, validation::invalid};
use serde::{Deserialize, Serialize};

use crate::{
    models::{
        User,
        review::{self, Audit},
        snapshot,
    },
    release,
};

#[derive(Clone, Section)]
struct DisableStorage {
    #[env("MARKET_DISABLE_DIR", default = "")]
    root: String,
}

pub(crate) fn directory() -> laravel::Result<PathBuf> {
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

#[derive(Clone, Serialize, Deserialize, PartialEq)]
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
    read_chain(None)
}

fn read_chain(next: Option<&str>) -> laravel::Result<Vec<Entry>> {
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
    let mut count = 0;
    for item in fs::read_dir(&dir)? {
        if item?.file_name().to_string_lossy().starts_with("event-") {
            count += 1;
        }
    }
    if let Some(expected) = next {
        let sequence = head.sequence.checked_add(1).ok_or_else(|| Error::msg("禁用序号超限"))?;
        let path = dir.join(entry_name(sequence));
        if !path.symlink_metadata()?.is_file() {
            return Err(Error::msg("下一条禁用记录异常"));
        }
        let bytes = fs::read(path)?;
        if release::sha256(&bytes) != expected {
            return Err(Error::msg("下一条禁用文件与确认摘要不符"));
        }
        let event: Entry = serde_json::from_slice(&bytes)?;
        if event != Entry::new(previous.clone(), event.payload.0.clone())? {
            return Err(Error::msg("下一条记录与原有禁用链不符"));
        }
        entries.push(event);
    }
    if previous != head || count != entries.len() {
        return Err(Error::msg("独立禁用水位与记录不符"));
    }
    Ok(entries)
}

pub(crate) async fn initialize_legacy(actor: &str) -> laravel::Result<()> {
    db::transaction(async |tx| {
        let id = snapshot::lock_current(tx)
            .await?
            .ok_or_else(|| Error::msg("没有可升级的旧版快照"))?;
        let pristine = db::query!(
            tx,
            "SELECT (SELECT count(*) FROM snapshots)=1
                AND (SELECT generation FROM current_snapshot WHERE id=1)=0
                AND NOT EXISTS(SELECT FROM disable_events)
                AND NOT EXISTS(SELECT FROM disabled_paths)
                AND NOT EXISTS(SELECT FROM disabled_hashes)
                AND NOT EXISTS(SELECT FROM audit_events)"
        )
        .scalar::<bool>()
        .await?;
        let current = db::query!(tx, "SELECT * FROM snapshots WHERE id={id}")
            .select_one_as::<snapshot::Snapshot>()
            .await?
            .ok_or_else(|| Error::msg("未找到当前快照"))?;
        if pristine != Some(true)
            || current.archive_sha256.as_deref() != Some(release::ARCHIVE_SHA256)
            || current.catalog_sha256 != release::CATALOG_SHA256
            || release::sha256(current.catalog.as_bytes()) != release::CATALOG_SHA256
        {
            return Err(Error::msg("仅支持未生成代次、无任何审计或禁用记录的原版单快照旧库"));
        }
        let generation = snapshot::switch(tx, id).await?;
        review::record(
            tx,
            Audit {
                actor_id: None,
                actor: actor.to_owned(),
                action: "initialized".into(),
                reason: "首次升级，已核实从未禁用包".into(),
                revision_id: None,
                from_snapshot_id: Some(id),
                to_snapshot_id: Some(id),
                generation,
                details: serde_json::json!({"archive_sha256":release::ARCHIVE_SHA256}),
            },
        )
        .await?;
        task::spawn_blocking(|| initialize_marker(&directory()?)).await??;
        verify(tx).await
    })
    .await
}

fn initialize_marker(dir: &Path) -> laravel::Result<()> {
    if fs::read_dir(dir)?.next().is_some() {
        return Err(Error::msg("禁用记录目录非空，必须先核实已有记录"));
    }
    persist(dir, "head.json", &Head::empty(), false)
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
                initialize_marker(&dir)?;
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

pub(crate) async fn journal_sequence() -> laravel::Result<u64> {
    Ok(task::spawn_blocking(trusted_entries).await??.len() as u64)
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

async fn replay_audit(tx: &mut db::Transaction<'_>, entry: &Entry) -> laravel::Result<()> {
    let record = &entry.payload;
    let revision_id = record.revision_id;
    let generation = record.generation;
    let actor = &record.actor;
    let reason = &record.reason;
    let action = match record.mode.as_str() {
        "delist" => "delisted",
        "withdraw" => "withdrawn",
        _ => return Err(Error::msg("禁用记录操作无效")),
    };
    let at: laravel::time::Timestamp = record.at.parse()?;
    let sequence = entry.sequence.to_string();
    let details = db::Json(serde_json::json!({
        "path":record.path,"paths":record.paths,"hash":record.hash,"sequence":entry.sequence,
        "replayed":true,"original_actor_id":record.actor_id,"original_revision_id":revision_id,
    }));
    db::query!(
        tx,
        "INSERT INTO audit_events(actor,action,reason,revision_id,generation,details,created_at)
         SELECT {actor},{action},{reason},(SELECT id FROM plugin_revisions WHERE id={revision_id}),
                {generation},{details},{at}
         WHERE NOT EXISTS (SELECT FROM audit_events WHERE action={action} AND details->>'sequence'={sequence})"
    )
    .insert()
    .await?;
    Ok(())
}

pub(crate) async fn repair_head(tx: &mut db::Transaction<'_>, event_sha256: &str) -> laravel::Result<()> {
    let expected = event_sha256.to_owned();
    let mut entries = task::spawn_blocking(move || read_chain(Some(&expected))).await??;
    let event = entries.pop().ok_or_else(|| Error::msg("没有待接续的禁用记录"))?;
    if registered(tx).await? != entries {
        return Err(Error::msg("数据库与原水位不符，拒绝修复"));
    }
    let decision = &event.payload;
    let actor_id = decision.actor_id;
    let operator = db::query!(
        tx,
        "SELECT name FROM users WHERE id={actor_id} AND role='operator' AND email_verified_at IS NOT NULL FOR SHARE"
    )
    .scalar::<String>()
    .await?;
    let all = listed_packages(tx).await?;
    let target = all
        .iter()
        .find(|item| item.path == decision.path)
        .ok_or_else(|| Error::msg("禁用目标与原目录不符"))?;
    let expected_hash = match decision.mode.as_str() {
        "delist" => None,
        "withdraw" => Some(target.sha256.to_ascii_lowercase()),
        _ => return Err(Error::msg("无效的禁用动作")),
    };
    let expected_paths = target_paths(&all, &target.path, expected_hash.as_deref());
    if decision.generation != snapshot::generation(tx).await? + 1
        || decision.revision_id != target.revision_id
        || decision.hash != expected_hash
        || !expected_paths.iter().eq(decision.paths.iter())
        || operator.as_ref() != Some(&decision.actor)
        || decision.reason.trim().is_empty()
        || decision.reason.chars().count() > 2000
    {
        return Err(Error::msg("未完成的禁用决定与操作者、代次或停发范围不符"));
    }
    register(tx, &event).await?;
    replay_audit(tx, &event).await?;
    let expected = event_sha256.to_owned();
    task::spawn_blocking(move || -> laravel::Result<()> {
        if read_chain(Some(&expected))?.last() != Some(&event) {
            return Err(Error::msg("核对期间禁用记录发生变化"));
        }
        persist(&directory()?, "head.json", &event.head(), true)
    })
    .await??;
    verify(tx).await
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
        replay_audit(tx, entry).await?;
    }
    verify(tx).await?;
    Ok(trusted.len() as u64)
}

pub async fn current() -> laravel::Result<Option<snapshot::Snapshot>> {
    Ok(current_with_catalog().await?.map(|(snapshot, _)| snapshot))
}

pub(crate) async fn current_with_catalog() -> laravel::Result<Option<(snapshot::Snapshot, release::Catalog)>> {
    db::transaction(async |tx| {
        let current = db::query!(
            tx,
            "SELECT s.* FROM current_snapshot c JOIN snapshots s ON s.id=c.snapshot_id WHERE c.id=1 FOR SHARE OF c"
        )
        .select_one_as::<snapshot::Snapshot>()
        .await?;
        let Some(active) = current else {
            return Ok(None);
        };
        let catalog = release::validate_catalog(active.catalog.as_bytes()).map_err(Error::msg)?;
        snapshot::ensure_enabled(tx, &catalog).await?;
        Ok(Some((active, catalog)))
    })
    .await
}

pub async fn download_allowed(tx: &mut db::Transaction<'_>, package: &snapshot::Package) -> laravel::Result<bool> {
    file_allowed(tx, &package.path, &package.sha256).await
}

pub(crate) async fn file_allowed(tx: &mut db::Transaction<'_>, path: &str, hash: &str) -> laravel::Result<bool> {
    db::query!(
        tx,
        "SELECT id FROM current_snapshot WHERE id=1 AND snapshot_id IS NOT NULL FOR SHARE"
    )
    .scalar::<i32>()
    .await?
    .ok_or_else(|| Error::msg("缺少上线指针"))?;
    verify(tx).await?;
    Ok(db::query!(
        tx,
        "SELECT NOT EXISTS(SELECT FROM disabled_paths WHERE path={path})
         AND NOT EXISTS(SELECT FROM disabled_hashes WHERE sha256={hash})"
    )
    .scalar::<bool>()
    .await?
        == Some(true))
}

#[derive(Serialize, db::FromRow)]
pub struct ListedPackage {
    path: String,
    sha256: String,
    plugin_key: String,
    version: String,
    driver: String,
    active: bool,
    #[serde(skip)]
    revision_id: Option<u64>,
}

pub async fn packages() -> laravel::Result<Vec<ListedPackage>> {
    db::transaction(async |tx| listed_packages(tx).await).await
}

async fn listed_packages(tx: &mut db::Transaction<'_>) -> laravel::Result<Vec<ListedPackage>> {
    db::query!(
        tx,
        "SELECT p.path,p.sha256,i.plugin_key,i.version,i.driver,i.revision_id,
            (EXISTS(SELECT FROM snapshot_packages sp JOIN current_snapshot c ON c.snapshot_id=sp.snapshot_id
                   WHERE c.id=1 AND sp.package_id=p.id) OR EXISTS(SELECT FROM published_themes t
                    WHERE t.revision_id=i.revision_id AND i.driver='universal' AND t.access='free')) AS active
         FROM packages p JOIN package_identities i ON p.id=i.package_id
         WHERE NOT EXISTS(SELECT FROM disabled_paths x WHERE x.path=p.path)
           AND NOT EXISTS(SELECT FROM disabled_hashes x WHERE x.sha256=lower(p.sha256))
         ORDER BY active DESC, i.plugin_key, i.version, i.driver,p.path"
    )
    .select_as()
    .await
}

#[derive(Serialize)]
pub struct Preview {
    mode: String,
    path: String,
    generation: u64,
    digest: String,
    affected: Vec<String>,
    paths: Vec<String>,
    #[serde(skip)]
    hash: Option<String>,
    #[serde(skip)]
    revision_id: Option<u64>,
    #[serde(skip)]
    catalog: Option<String>,
}

#[derive(Default)]
struct Disabled {
    paths: BTreeSet<String>,
    hashes: BTreeSet<String>,
}

impl Disabled {
    fn blocks(&self, file: &release::Download) -> bool {
        self.paths.contains(&file.file) || self.hashes.contains(&file.sha256.to_ascii_lowercase())
    }

    fn prune(&self, source: &release::Catalog) -> laravel::Result<(release::Catalog, Vec<String>)> {
        let mut result = source.clone();
        let mut removed = BTreeSet::new();
        let mut affected = Vec::new();
        if result.connector.as_ref().is_some_and(|c| self.blocks(&c.download)) {
            result.connector = None;
            affected.push("marketplace · 入口包".to_owned());
        }
        loop {
            let mut changed = false;
            for plugin in &mut result.plugins {
                plugin.downloads.retain(|driver, file| {
                    let missing = plugin
                        .required
                        .iter()
                        .find(|required| removed.contains(&((*required).clone(), driver.clone())));
                    if !self.blocks(file) && missing.is_none() {
                        return true;
                    }
                    let mut item = format!("{} {} · {driver}", plugin.id, plugin.version);
                    if let Some(key) = missing {
                        item.push_str(&format!("（依赖 {key}）"));
                    }
                    affected.push(item);
                    removed.insert((plugin.id.clone(), driver.clone()));
                    changed = true;
                    false
                });
            }
            result.plugins.retain(|p| !p.downloads.is_empty());
            // With no remote realip, the v2.2.0 builtin needs log on every driver.
            if !result.plugins.iter().any(|p| p.id == "realip")
                && let Some(log) = result.plugins.iter_mut().find(|p| p.id == "log")
                && log.downloads.len() < release::DRIVERS.len()
            {
                for driver in log.downloads.keys() {
                    affected.push(format!("log {} · {driver}（内置 realip 要求全库适配）", log.version));
                    removed.insert((log.id.clone(), driver.clone()));
                }
                log.downloads.clear();
                changed = true;
            }
            if !changed {
                break;
            }
        }
        release::validate_catalog(&serde_json::to_vec(&result)?).map_err(Error::msg)?;
        Ok((result, affected))
    }
}

pub async fn filtered_catalog(
    tx: &mut db::Transaction<'_>,
    source: &release::Catalog,
) -> laravel::Result<release::Catalog> {
    verify(tx).await?;
    let paths = db::query!(tx, "SELECT path FROM disabled_paths")
        .select_as::<String>()
        .await?;
    let hashes = db::query!(tx, "SELECT sha256 FROM disabled_hashes")
        .select_as::<String>()
        .await?;
    let disabled = Disabled {
        paths: paths.into_iter().collect(),
        hashes: hashes.into_iter().collect(),
    };
    Ok(disabled.prune(source)?.0)
}

pub async fn preview(mode: &str, path: &str) -> laravel::Result<Option<Preview>> {
    db::transaction(async |tx| {
        if db::query!(
            tx,
            "SELECT id FROM current_snapshot WHERE id=1 AND snapshot_id IS NOT NULL FOR SHARE"
        )
        .scalar::<i32>()
        .await?
        .is_none()
        {
            return Ok(None);
        }
        candidate(tx, mode, path).await
    })
    .await
}

fn target_paths(all: &[ListedPackage], path: &str, hash: Option<&str>) -> BTreeSet<String> {
    let mut paths = BTreeSet::from([path.to_owned()]);
    if let Some(digest) = hash {
        paths.extend(
            all.iter()
                .filter(|entry| entry.sha256.eq_ignore_ascii_case(digest))
                .map(|p| p.path.clone()),
        );
    }
    paths
}

async fn candidate(tx: &mut db::Transaction<'_>, mode: &str, path: &str) -> laravel::Result<Option<Preview>> {
    if !matches!(mode, "delist" | "withdraw") {
        return Ok(None);
    }
    let all = listed_packages(tx).await?;
    let Some(target) = all.iter().find(|p| p.path == path) else {
        return Ok(None);
    };
    let Some(current) = db::query!(
        tx,
        "SELECT s.* FROM snapshots s JOIN current_snapshot c ON c.snapshot_id=s.id WHERE c.id=1"
    )
    .select_one_as::<snapshot::Snapshot>()
    .await?
    else {
        return Ok(None);
    };
    let generation = snapshot::generation(tx).await?;
    let source = release::validate_catalog(current.catalog.as_bytes()).map_err(Error::msg)?;
    snapshot::ensure_enabled(tx, &source).await?;
    let hash = (mode == "withdraw").then(|| target.sha256.to_ascii_lowercase());
    let disabled = Disabled {
        paths: target_paths(&all, path, hash.as_deref()),
        hashes: hash.iter().cloned().collect(),
    };
    let (result, mut affected) = disabled.prune(&source)?;
    for item in all
        .iter()
        .filter(|p| p.active && p.driver == "universal" && disabled.paths.contains(&p.path))
    {
        affected.push(format!("{} {} · 主题", item.plugin_key, item.version));
    }
    for item in all.iter().filter(|p| !p.active && disabled.paths.contains(&p.path)) {
        affected.push(format!(
            "{} {} · {}（历史下载）",
            item.plugin_key, item.version, item.driver
        ));
    }
    let catalog = if source.plugins == result.plugins && source.connector.is_some() == result.connector.is_some() {
        None
    } else {
        Some(serde_json::to_string(&result)?)
    };
    let paths: Vec<_> = disabled.paths.into_iter().collect();
    let digest = release::sha256(&serde_json::to_vec(&(generation, mode, path, &hash, &paths, &catalog))?);
    Ok(Some(Preview {
        mode: mode.to_owned(),
        path: path.to_owned(),
        generation,
        digest,
        affected,
        paths,
        hash,
        revision_id: target.revision_id,
        catalog,
    }))
}

pub async fn confirm(
    user: &User,
    mode: &str,
    path: &str,
    generation: u64,
    digest: &str,
    reason: &str,
) -> laravel::Result<()> {
    let actor_id = user.id;
    db::transaction(async |tx| {
        let Some(from) = snapshot::lock_current(tx).await? else {
            invalid!(preview => "尚未上线，请刷新页面。");
        };
        let actor = db::query!(
            tx,
            "SELECT * FROM users WHERE id={actor_id} AND role='operator' AND email_verified_at IS NOT NULL FOR UPDATE"
        )
        .select_one_as::<User>()
        .await?
        .ok_or_else(|| laravel::abort(403))?;
        let Some(selected) = candidate(tx, mode, path).await? else {
            invalid!(preview => "包已失效，请重新预览。");
        };
        if selected.generation != generation || selected.digest != digest {
            invalid!(preview => "禁用范围已变化，请重新预览。");
        }
        let to = match &selected.catalog {
            Some(catalog) => snapshot::write_catalog(tx, catalog, None).await?,
            None => from,
        };
        let generation = snapshot::switch(tx, to).await?;
        let previous = registered(tx)
            .await?
            .last()
            .map(Entry::head)
            .unwrap_or_else(Head::empty);
        let decision = Decision {
            mode: mode.to_owned(),
            path: path.to_owned(),
            paths: selected.paths,
            hash: selected.hash,
            actor_id,
            actor: actor.name,
            reason: reason.to_owned(),
            revision_id: selected.revision_id,
            generation,
            at: laravel::now().timestamp().to_string(),
        };
        let entry = Entry::new(previous, decision)?;
        review::record(
            tx,
            Audit {
                actor_id: Some(actor_id),
                actor: entry.payload.actor.clone(),
                action: if mode == "delist" { "delisted" } else { "withdrawn" }.into(),
                reason: reason.to_owned(),
                revision_id: selected.revision_id,
                from_snapshot_id: Some(from),
                to_snapshot_id: Some(to),
                generation,
                details: serde_json::json!({
                    "path":path, "paths":entry.payload.paths, "hash":entry.payload.hash,
                    "affected":selected.affected, "sequence":entry.sequence,
                }),
            },
        )
        .await?;
        register(tx, &entry).await?;
        // Keep the pointer locked until durable evidence exists. A failed commit then closes distribution until replay.
        task::spawn_blocking(move || -> laravel::Result<()> {
            let dir = directory()?;
            persist(&dir, &entry_name(entry.sequence), &entry, false)?;
            persist(&dir, "head.json", &entry.head(), true)
        })
        .await??;
        Ok(())
    })
    .await
}
