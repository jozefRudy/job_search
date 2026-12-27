use jobsearch::db::Db;
use tempfile::NamedTempFile;

pub async fn temp_db() -> anyhow::Result<(NamedTempFile, Db)> {
    let tmp = NamedTempFile::new()?;
    let db = Db::open(tmp.path()).await?;
    Ok((tmp, db))
}
