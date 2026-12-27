use crate::models::User;
use laravel::{db, time::civil::Date};
use serde::Serialize;

#[derive(Serialize, db::FromRow)]
pub struct Counts {
    day: String,
    plugin_key: String,
    version: String,
    driver: String,
    pub requests: i64,
}

#[laravel::query]
pub struct Filters {
    #[default]
    pub from: String,
    #[default]
    pub to: String,
    #[default]
    pub plugin: String,
    #[default]
    pub driver: String,
    #[default]
    pub version: String,
}

pub async fn record(tx: &mut db::Transaction<'_>, package_id: u64) -> laravel::Result<()> {
    let updated = db::query!(
        tx,
        "INSERT INTO download_counts(day,package_id,driver,requests)
         SELECT (statement_timestamp() AT TIME ZONE 'UTC')::date,package_id,driver,1
         FROM package_identities WHERE package_id={package_id}
         ON CONFLICT(day,package_id,driver) DO UPDATE SET requests=download_counts.requests+1
         RETURNING requests"
    )
    .scalar::<i64>()
    .await?;
    updated.ok_or_else(|| laravel::Error::msg("缺少已发布的插件包登记"))?;
    Ok(())
}

pub async fn report(user: &User, filters: &Filters) -> laravel::Result<Vec<Counts>> {
    let Filters {
        from,
        to,
        plugin,
        driver,
        version,
    } = filters;
    let first = from.parse::<Date>().ok();
    let last = to.parse::<Date>().ok();
    if (!from.is_empty() && first.is_none())
        || (!to.is_empty() && last.is_none())
        || first.zip(last).is_some_and(|(start, end)| start > end)
        || (!driver.is_empty()
            && !matches!(
                driver.as_str(),
                "universal" | "connector" | "mysql" | "sqlite" | "postgres"
            ))
        || plugin.len() > 64
        || version.chars().count() > 128
        || plugin.contains('\0')
        || version.contains('\0')
    {
        return Err(laravel::abort(400));
    }
    let owner = user.id;
    let all = user.is_operator();
    db::query!(
        "SELECT to_char(d.day, 'YYYY-MM-DD') AS day, i.plugin_key, i.version, d.driver,
                SUM(d.requests)::bigint AS requests
         FROM download_counts d JOIN package_identities i ON i.package_id=d.package_id
         WHERE ({all} OR EXISTS(SELECT 1 FROM plugins p WHERE p.plugin_key=i.plugin_key AND p.owner_id={owner}))
           AND ({plugin}='' OR i.plugin_key={plugin}) AND ({version}='' OR i.version={version})
           AND ({driver}='' OR d.driver={driver})
           AND ({first}::date IS NULL OR d.day>={first})
           AND ({last}::date IS NULL OR d.day<={last})
         GROUP BY d.day,i.plugin_key,i.version,d.driver
         ORDER BY d.day DESC,i.plugin_key,i.version,d.driver"
    )
    .select_as::<Counts>()
    .await
}
