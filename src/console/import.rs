use std::path::PathBuf;

use laravel::console::{Console, command};

use crate::release;

/// 核验本地 v2.2.0 正式市场归档。
#[command("marketplace:import")]
async fn import(
    /// 本地 ZIP 文件
    archive: PathBuf,
    /// 仅核验，不保存、不激活
    #[arg(long)]
    dry_run: bool,
    console: &mut Console,
) -> u8 {
    if !dry_run {
        console.error("请指定 --dry-run 试导入");
        return 2;
    }
    let verified = match release::verify(&archive) {
        Ok(verified) => verified,
        Err(error) => {
            console.error(format!("{} 核验失败，{error}", archive.display()));
            return 1;
        }
    };
    let catalog = verified.catalog();
    console.line(format!("归档 SHA-256 {}", release::ARCHIVE_SHA256));
    console.line(format!("catalog.json SHA-256 {}", release::CATALOG_SHA256));
    for plugin in &catalog.plugins {
        console.line(format!("插件通过 {} {} {}", plugin.id, plugin.name, plugin.version));
        for (driver, download) in &plugin.downloads {
            console.line(format!(
                "驱动包通过 {driver} {} {} 字节 {}",
                download.file, download.size, download.sha256
            ));
        }
    }
    if let Some(connector) = &catalog.connector {
        let download = &connector.download;
        console.line(format!(
            "入口包通过 connector {} {} {} 字节 {}",
            connector.id, download.file, download.size, download.sha256
        ));
    }
    console.success("试导入成功，10 个插件、30 份驱动包、1 份独立入口包，未写入");
    0
}
