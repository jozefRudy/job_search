use crate::models::{Data, Job, JobFilter, NewJob, Paginated, Platform, Rating, Sort};
use anyhow::Result;
use sha2::{Digest, Sha256};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqliteSynchronous};
use std::collections::HashMap;
use std::str::FromStr;

fn job_content_hash(job: &NewJob) -> String {
    let canonical = format!(
        "{} {}",
        job.company.as_deref().unwrap_or(""),
        job.advert_text()
    );
    let normalized = canonical
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    hex::encode(Sha256::digest(normalized))
}

#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpsertResult {
    New(i64),
    Updated(i64),
    Duplicate(i64),
}

impl UpsertResult {
    #[must_use]
    pub fn id(&self) -> i64 {
        match *self {
            Self::New(id) | Self::Updated(id) | Self::Duplicate(id) => id,
        }
    }
}

#[derive(Clone)]
pub struct Db {
    pool: SqlitePool,
}

impl Db {
    pub async fn open(path: &std::path::Path) -> Result<Self> {
        let options = SqliteConnectOptions::from_str(&format!("sqlite:{}", path.display()))?
            .create_if_missing(true)
            .foreign_keys(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .pragma("temp_store", "MEMORY")
            .pragma("mmap_size", "134217728")
            .pragma("journal_size_limit", "67108864")
            .pragma("cache_size", "2000");

        let pool = SqlitePool::connect_with(options).await?;
        sqlx::migrate!("./migrations").run(&pool).await?;

        Ok(Self { pool })
    }

    pub async fn upsert_job(&self, job: &NewJob) -> Result<UpsertResult> {
        anyhow::ensure!(
            !job.external_id.is_empty(),
            "empty external_id for platform {}",
            job.platform
        );
        let tags = serde_json::to_string(&job.tags)?;
        let raw = serde_json::to_string(&job.raw)?;
        let created_at = job.created_at.naive_utc();
        let content_hash = job_content_hash(job);

        let existing_id = sqlx::query_scalar!(
            "SELECT id FROM jobs WHERE platform = ?1 AND external_id = ?2",
            job.platform,
            job.external_id,
        )
        .fetch_optional(&self.pool)
        .await?
        .flatten();

        if let Some(id) = existing_id {
            sqlx::query!(
                r#"
                UPDATE jobs
                SET title = ?1,
                    url = ?2,
                    budget = ?3,
                    tags = ?4,
                    raw = ?5,
                    content_hash = ?6,
                    updated_at = CURRENT_TIMESTAMP
                WHERE id = ?7
                "#,
                job.title,
                job.url,
                job.budget,
                tags,
                raw,
                content_hash,
                id,
            )
            .execute(&self.pool)
            .await?;
            return Ok(UpsertResult::Updated(id));
        }

        let duplicate_id = if job.has_description() {
            sqlx::query_scalar!(
                "SELECT id FROM jobs WHERE content_hash = ?1 LIMIT 1",
                content_hash,
            )
            .fetch_optional(&self.pool)
            .await?
            .flatten()
        } else {
            None
        };

        if let Some(id) = duplicate_id {
            return Ok(UpsertResult::Duplicate(id));
        }

        let id = sqlx::query_scalar!(
            r#"
            INSERT INTO jobs (platform, external_id, title, url, budget, tags, raw, created_at, remote, content_hash, vectorized)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, FALSE)
            RETURNING id
            "#,
            job.platform,
            job.external_id,
            job.title,
            job.url,
            job.budget,
            tags,
            raw,
            created_at,
            job.remote,
            content_hash,
        )
        .fetch_one(&self.pool)
        .await?;

        Ok(UpsertResult::New(id))
    }

    pub async fn list_jobs(
        &self,
        platform: Option<Platform>,
        sort: Sort,
        limit: i64,
    ) -> Result<Vec<Job>> {
        let order_by = sort.order_by_sql();
        let sql = format!(
            r"
            SELECT
                j.id, j.platform, j.external_id, j.title,
                j.url, j.budget, j.tags, j.raw, j.created_at, j.updated_at,
                j.rating, j.remote, r.note, r.applied_at
            FROM jobs j
            LEFT JOIN reactions r ON r.job_id = j.id
            WHERE (?1 IS NULL OR j.platform = ?1)
            ORDER BY {order_by} LIMIT ?2
            "
        );
        let rows = sqlx::query_as::<_, JobRow>(&sql)
            .bind(platform)
            .bind(limit)
            .fetch_all(&self.pool)
            .await?;
        Ok(rows.into_iter().map(std::convert::Into::into).collect())
    }

    pub async fn filter_jobs_paginated(
        &self,
        filter: &JobFilter,
        sort: Sort,
        limit: i64,
        offset: i64,
    ) -> Result<Paginated<Job>> {
        let total: i64 = sqlx::query_scalar!(
            r#"
            SELECT COUNT(*)
            FROM jobs j
            LEFT JOIN reactions r ON r.job_id = j.id
            WHERE (?1 IS NULL OR j.platform = ?1)
              AND (?2 IS NULL OR j.rating = ?2)
              AND (?3 IS NULL OR IIF(r.applied_at IS NOT NULL, 1, 0) = ?3)
              AND (?4 IS NULL OR j.remote = ?4)
              AND (?5 IS NULL OR j.created_at >= datetime('now', '-' || ?5 || ' days'))
            "#,
            filter.platform,
            filter.rating,
            filter.applied,
            filter.remote,
            filter.recency,
        )
        .fetch_one(&self.pool)
        .await?;
        let sql = Self::filter_jobs_ids_sql(sort);
        let ids = sqlx::query_scalar::<_, i64>(&sql)
            .bind(filter.platform)
            .bind(filter.rating)
            .bind(filter.applied)
            .bind(filter.remote)
            .bind(filter.recency)
            .bind(limit)
            .bind(offset)
            .fetch_all(&self.pool)
            .await?;

        let items = self.get_jobs(&ids).await?;
        Ok(Paginated { items, total })
    }

    fn filter_jobs_ids_sql(sort: Sort) -> String {
        let order_by = sort.order_by_sql();
        format!(
            r"
            SELECT j.id
            FROM jobs j
            LEFT JOIN reactions r ON r.job_id = j.id
            WHERE (?1 IS NULL OR j.platform = ?1)
              AND (?2 IS NULL OR j.rating = ?2)
              AND (?3 IS NULL OR IIF(r.applied_at IS NOT NULL, 1, 0) = ?3)
              AND (?4 IS NULL OR j.remote = ?4)
              AND (?5 IS NULL OR j.created_at >= datetime('now', '-' || ?5 || ' days'))
            ORDER BY {order_by} LIMIT ?6 OFFSET ?7
            "
        )
    }

    pub async fn get_jobs(&self, ids: &[i64]) -> Result<Vec<Job>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }

        let ids_json = serde_json::to_string(ids)?;
        let rows = sqlx::query_as::<_, JobRow>(
            r"
            SELECT
                j.id, j.platform, j.external_id, j.title,
                j.url, j.budget, j.tags, j.raw, j.created_at, j.updated_at,
                j.rating, j.remote, r.note, r.applied_at
            FROM jobs j
            LEFT JOIN reactions r ON r.job_id = j.id
            WHERE j.id IN (SELECT value FROM json_each(?1))
            ORDER BY j.id
            ",
        )
        .bind(ids_json)
        .fetch_all(&self.pool)
        .await?;

        // we need to maintain original order, so this just re-orders
        let by_id: HashMap<i64, Job> = rows.into_iter().map(|r: JobRow| (r.id, r.into())).collect();
        let jobs: Vec<Job> = ids.iter().filter_map(|id| by_id.get(id).cloned()).collect();
        Ok(jobs)
    }

    pub async fn get_job(&self, id: i64) -> Result<Option<Job>> {
        let row = sqlx::query_as!(
            JobRow,
            r#"
            SELECT
                j.id, j.platform, j.external_id, j.title,
                j.url, j.budget, j.tags, j.raw, j.created_at, j.updated_at,
                j.rating, j.remote, r.note, r.applied_at
            FROM jobs j
            LEFT JOIN reactions r ON r.job_id = j.id
            WHERE j.id = ?1
            "#,
            id
        )
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(std::convert::Into::into))
    }

    pub async fn set_applied(
        &self,
        job_id: i64,
        note: Option<&str>,
        applied_at: chrono::DateTime<chrono::Utc>,
    ) -> Result<()> {
        let applied_at_naive = applied_at.naive_utc();
        sqlx::query!(
            "INSERT INTO reactions (job_id, note, applied_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(job_id) DO UPDATE SET
                note = excluded.note,
                applied_at = excluded.applied_at",
            job_id,
            note,
            applied_at_naive
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn unset_applied(&self, job_id: i64) -> Result<()> {
        sqlx::query!("DELETE FROM reactions WHERE job_id = ?1", job_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn set_rating(&self, ids: &[i64], rating: Rating) -> Result<()> {
        let ids_json = serde_json::to_string(ids)?;
        sqlx::query!(
            "UPDATE jobs SET rating = ?1 WHERE id IN (SELECT value FROM json_each(?2))",
            rating,
            ids_json
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Remote is insert-only here: re-fetch must not clobber a manual correction.
    /// Returns the ids actually updated, so callers can name skipped ones.
    pub async fn set_remote(&self, ids: &[i64], remote: bool) -> Result<Vec<i64>> {
        let ids_json = serde_json::to_string(ids)?;
        let updated = sqlx::query_scalar!(
            r#"UPDATE jobs SET remote = ?1 WHERE id IN (SELECT value FROM json_each(?2)) RETURNING id AS "id!: i64""#,
            remote,
            ids_json
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(updated)
    }

    /// Note-only write; `applied_at` is left untouched.
    pub async fn set_note(&self, job_id: i64, note: &str) -> Result<()> {
        let note = (!note.is_empty()).then_some(note);
        let result = sqlx::query!(
            "UPDATE reactions SET note = ?1 WHERE job_id = ?2",
            note,
            job_id
        )
        .execute(&self.pool)
        .await?;
        anyhow::ensure!(result.rows_affected() > 0, "job {job_id} is not applied");
        Ok(())
    }

    /// Copy non-null liked state from `source_path` into self, matching by
    /// (platform, `external_id`). Ignore rows missing in target.
    pub async fn sync_likes(&self, source_path: &str) -> Result<u64> {
        let mut conn = self.pool.acquire().await?;

        sqlx::query("ATTACH DATABASE ? AS source")
            .bind(source_path)
            .execute(&mut *conn)
            .await?;

        let result = sqlx::query(
            r"
            UPDATE jobs
            SET rating = s.rating
            FROM source.jobs AS s
            WHERE jobs.platform = s.platform
              AND jobs.external_id = s.external_id
              AND s.rating <> 'neutral'
            ",
        )
        .execute(&mut *conn)
        .await;

        let _ = sqlx::query("DETACH DATABASE source")
            .execute(&mut *conn)
            .await;

        Ok(result?.rows_affected())
    }

    pub async fn update_raw(&self, id: i64, raw: &Data) -> Result<()> {
        let raw_str = serde_json::to_string(raw)?;
        sqlx::query!(
            "UPDATE jobs SET raw = ?1, updated_at = CURRENT_TIMESTAMP WHERE id = ?2",
            raw_str,
            id
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Fetch job id by platform + `external_id`.
    pub async fn find_job_id(&self, platform: &Platform, external_id: &str) -> Result<Option<i64>> {
        let id = sqlx::query_scalar!(
            "SELECT id FROM jobs WHERE platform = ?1 AND external_id = ?2",
            platform,
            external_id
        )
        .fetch_optional(&self.pool)
        .await?
        .flatten();
        Ok(id)
    }

    pub async fn filter_new(&self, platform: &Platform, ids: &[String]) -> Result<Vec<String>> {
        let ids_json = serde_json::to_string(ids)?;
        let platform = platform.to_string();
        let pending: Vec<String> = sqlx::query_scalar(
            r"
            SELECT value
            FROM json_each(?1)
            WHERE value NOT IN (SELECT external_id FROM jobs WHERE platform = ?2)
              AND value NOT IN (SELECT external_id FROM rejected_jobs WHERE platform = ?2)
            ",
        )
        .bind(&ids_json)
        .bind(&platform)
        .fetch_all(&self.pool)
        .await?;
        Ok(pending)
    }

    pub async fn mark_rejected(
        &self,
        platform: &Platform,
        external_id: &str,
        reason: &str,
    ) -> Result<()> {
        sqlx::query!(
            r#"
            INSERT INTO rejected_jobs (platform, external_id, reason)
            VALUES (?1, ?2, ?3)
            ON CONFLICT(platform, external_id) DO UPDATE SET
                reason = excluded.reason,
                rejected_at = CURRENT_TIMESTAMP
            "#,
            platform,
            external_id,
            reason,
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn is_rejected(&self, platform: &Platform, external_id: &str) -> Result<bool> {
        let count: i64 = sqlx::query_scalar!(
            "SELECT COUNT(*) FROM rejected_jobs WHERE platform = ?1 AND external_id = ?2",
            platform,
            external_id,
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(count > 0)
    }

    /// Check whether a Hacker News job post with the same company and role
    /// already exists with a `created_at` later than `since`.
    pub async fn has_similar_hackernews_post(
        &self,
        company: &str,
        role: &str,
        since: chrono::DateTime<chrono::Utc>,
    ) -> Result<bool> {
        let cutoff = since.naive_utc();
        let company = Some(company);
        let count: i64 = sqlx::query_scalar!(
            r#"
            SELECT COUNT(*)
            FROM jobs
            WHERE platform = 'hackernews'
              AND json_extract(raw, '$.detail.company') = ?1
              AND json_extract(raw, '$.detail.role') = ?2
              AND created_at > ?3
            "#,
            company,
            role,
            cutoff,
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(count > 0)
    }

    /// Fetch `updated_at` for a job by platform + `external_id`.
    pub async fn job_updated_at(
        &self,
        platform: &Platform,
        external_id: &str,
    ) -> Result<Option<chrono::DateTime<chrono::Utc>>> {
        let row = sqlx::query_scalar!(
            "SELECT updated_at FROM jobs WHERE platform = ?1 AND external_id = ?2",
            platform,
            external_id
        )
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(|dt| dt.and_utc()))
    }

    pub async fn delete_jobs(&self, ids: &[i64]) -> Result<u64> {
        let ids_json = serde_json::to_string(ids)?;
        let rows = sqlx::query!(
            "DELETE FROM jobs WHERE id IN (SELECT value FROM json_each(?1))",
            ids_json
        )
        .execute(&self.pool)
        .await?;
        Ok(rows.rows_affected())
    }

    pub async fn stats(&self) -> Result<Stats> {
        let total = sqlx::query_scalar!("SELECT COUNT(*) FROM jobs")
            .fetch_one(&self.pool)
            .await?;

        let by_platform_rows =
            sqlx::query!("SELECT platform, COUNT(*) as count FROM jobs GROUP BY platform")
                .fetch_all(&self.pool)
                .await?;
        let by_platform: Vec<(String, i64)> = by_platform_rows
            .into_iter()
            .map(|r| (r.platform, r.count))
            .collect();

        Ok(Stats { total, by_platform })
    }

    pub async fn mark_vectorized(&self, ids: &[i64]) -> Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let ids_json = serde_json::to_string(ids)?;
        sqlx::query!(
            "UPDATE jobs SET vectorized = TRUE WHERE id IN (SELECT value FROM json_each(?1))",
            ids_json
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn reset_vectorized(&self) -> Result<()> {
        sqlx::query!("UPDATE jobs SET vectorized = FALSE")
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn get_unvectorized_job_ids(&self, limit: i64) -> Result<Vec<i64>> {
        let ids = sqlx::query_scalar!(
            r#"
            SELECT id
            FROM jobs
            WHERE vectorized = FALSE
            ORDER BY created_at ASC
            LIMIT ?1
            "#,
            limit
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(ids.into_iter().flatten().collect())
    }

    pub async fn filter_vectorized_job_ids(&self, filter: &JobFilter) -> Result<Vec<i64>> {
        let ids = sqlx::query_scalar!(
            r#"
            SELECT j.id
            FROM jobs j
            LEFT JOIN reactions r ON r.job_id = j.id
            WHERE (?1 IS NULL OR j.platform = ?1)
              AND (?2 IS NULL OR j.rating = ?2)
              AND (?3 IS NULL OR IIF(r.applied_at IS NOT NULL, 1, 0) = ?3)
              AND (?4 IS NULL OR j.remote = ?4)
              AND j.vectorized = TRUE
              AND (?5 IS NULL OR j.created_at >= datetime('now', '-' || ?5 || ' days'))
            ORDER BY j.id
            "#,
            filter.platform,
            filter.rating,
            filter.applied,
            filter.remote,
            filter.recency,
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(ids.into_iter().flatten().collect())
    }
}

#[derive(sqlx::FromRow)]
struct JobRow {
    id: i64,
    platform: Platform,
    external_id: String,
    title: String,
    url: String,
    budget: Option<String>,
    tags: String,
    raw: String,
    created_at: chrono::NaiveDateTime,
    updated_at: chrono::NaiveDateTime,
    rating: Rating,
    remote: bool,
    note: Option<String>,
    applied_at: Option<chrono::NaiveDateTime>,
}

impl From<JobRow> for Job {
    fn from(r: JobRow) -> Self {
        let raw: Data = serde_json::from_str(&r.raw)
            .unwrap_or_else(|e| panic!("failed to deserialize raw for job {}: {}", r.id, e));
        let company = raw.company();

        Job {
            id: r.id,
            platform: r.platform,
            external_id: r.external_id,
            title: r.title,
            url: r.url,
            budget: r.budget,
            tags: serde_json::from_str(&r.tags).unwrap_or_default(),
            raw,
            company,
            created_at: r.created_at.and_utc(),
            updated_at: r.updated_at.and_utc(),
            note: r.note,
            rating: r.rating,
            remote: r.remote,
            applied_at: r.applied_at.map(|dt| dt.and_utc()),
        }
    }
}

#[derive(Debug, serde::Serialize)]
pub struct Stats {
    pub total: i64,
    pub by_platform: Vec<(String, i64)>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{
        EfinancialcareersJobDetail, LinkedInJobDetail, NoFluffJobDetail, Platform, UpworkJobDetail,
    };

    fn temp_db() -> tempfile::NamedTempFile {
        tempfile::NamedTempFile::new().expect("temp db")
    }

    fn test_job(platform: Platform, external_id: &str, title: &str) -> NewJob {
        let raw = match platform {
            Platform::Upwork => Data::Upwork {
                detail: UpworkJobDetail::default(),
            },
            Platform::NoFluffJobs => Data::Nofluffjobs {
                detail: NoFluffJobDetail::default(),
            },
            Platform::Efinancialcareers => Data::Efinancialcareers {
                detail: EfinancialcareersJobDetail::default(),
            },
            Platform::Hackernews => Data::Hackernews {
                detail: crate::models::HackerNewsJobDetail::default(),
            },
            Platform::LinkedIn => Data::LinkedIn {
                detail: LinkedInJobDetail::default(),
            },
            Platform::Reddit => Data::Reddit {
                detail: crate::models::RedditJobDetail::default(),
            },
            Platform::Workatastartup => Data::Workatastartup {
                detail: crate::models::WorkAtStartupJobDetail::default(),
            },
            Platform::Wellfound => Data::Wellfound {
                detail: crate::models::WellfoundJobDetail::default(),
            },
            Platform::Justjoin => Data::Justjoin {
                detail: crate::models::JustjoinJobDetail::default(),
            },
            Platform::Remoterocketship => Data::Remoterocketship {
                detail: crate::models::RemoterocketshipJobDetail::default(),
            },
            Platform::Jobicy => Data::Jobicy {
                detail: crate::models::JobicyJobDetail::default(),
            },
            Platform::Remoteok => Data::Remoteok {
                detail: crate::models::RemoteokJobDetail::default(),
            },
            Platform::Himalayas => Data::Himalayas {
                detail: crate::models::HimalayasJobDetail::default(),
            },
            Platform::Greenhouse => Data::Greenhouse {
                detail: crate::models::AtsJobDetail::default(),
            },
            Platform::Ashby => Data::Ashby {
                detail: crate::models::AtsJobDetail::default(),
            },
            Platform::Lever => Data::Lever {
                detail: crate::models::AtsJobDetail::default(),
            },
            Platform::Other => Data::Other {
                detail: crate::models::OtherJobDetail::default(),
            },
        };
        NewJob {
            platform,
            external_id: external_id.to_string(),
            title: title.to_string(),
            url: format!("https://example.com/{external_id}"),
            budget: None,
            tags: vec![],
            raw,
            company: None,
            created_at: chrono::Utc::now(),
            remote: true,
        }
    }

    #[tokio::test]
    async fn test_upsert_and_list() -> Result<()> {
        let tmp = temp_db();
        let db = Db::open(tmp.path()).await?;

        let job = test_job(Platform::Upwork, "abc123", "Rust Dev");
        let id = db.upsert_job(&job).await?.id();
        assert!(id > 0);

        let jobs = db.list_jobs(None, Sort::Created, 10).await?;
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].title, "Rust Dev");
        Ok(())
    }

    #[tokio::test]
    async fn test_upsert_dedupes_by_content_hash() -> Result<()> {
        let tmp = temp_db();
        let db = Db::open(tmp.path()).await?;

        let mut a = test_job(Platform::Upwork, "u1", "Rust Dev");
        if let Data::Upwork { ref mut detail } = a.raw {
            detail.description = "Build a Rust API".to_string();
        }
        let mut b = test_job(Platform::Upwork, "u2", "Rust Dev");
        if let Data::Upwork { ref mut detail } = b.raw {
            detail.description = "Build a Rust API".to_string();
        }

        let id_a = db.upsert_job(&a).await?.id();
        let id_b = db.upsert_job(&b).await?.id();
        assert_eq!(id_a, id_b, "same content should return existing id");
        Ok(())
    }

    #[tokio::test]
    async fn test_upsert_dedupes_across_platforms() -> Result<()> {
        let tmp = temp_db();
        let db = Db::open(tmp.path()).await?;

        let mut a = test_job(Platform::Upwork, "u1", "Rust Dev");
        if let Data::Upwork { ref mut detail } = a.raw {
            detail.description = "Build a Rust API".to_string();
        }
        a.company = Some("Acme".to_string());
        let mut b = test_job(Platform::NoFluffJobs, "n1", "Rust Dev");
        if let Data::Nofluffjobs { ref mut detail } = b.raw {
            detail.description = "Build a Rust API".to_string();
        }
        b.company = Some("Acme".to_string());

        let id_a = db.upsert_job(&a).await?.id();
        let id_b = db.upsert_job(&b).await?.id();
        assert_eq!(
            id_a, id_b,
            "same content across platforms should return existing id"
        );
        Ok(())
    }

    #[tokio::test]
    async fn test_upsert_no_dedupe_without_description() -> Result<()> {
        let tmp = temp_db();
        let db = Db::open(tmp.path()).await?;

        let a = test_job(Platform::Upwork, "u1", "Rust Dev");
        let b = test_job(Platform::Upwork, "u2", "Rust Dev");

        let id_a = db.upsert_job(&a).await?.id();
        let id_b = db.upsert_job(&b).await?.id();
        assert_ne!(id_a, id_b, "jobs without description should not be deduped");
        Ok(())
    }

    #[tokio::test]
    async fn test_upsert_rejects_empty_external_id() -> Result<()> {
        let tmp = temp_db();
        let db = Db::open(tmp.path()).await?;

        let job = test_job(Platform::Upwork, "", "Rust Dev");
        assert!(db.upsert_job(&job).await.is_err());
        Ok(())
    }

    #[tokio::test]
    async fn test_upsert_updates_existing_by_external_id() -> Result<()> {
        let tmp = temp_db();
        let db = Db::open(tmp.path()).await?;

        let mut a = test_job(Platform::Upwork, "u1", "Rust Dev");
        if let Data::Upwork { ref mut detail } = a.raw {
            detail.description = "Original".to_string();
        }
        let mut a2 = test_job(Platform::Upwork, "u1", "Senior Rust Dev");
        if let Data::Upwork { ref mut detail } = a2.raw {
            detail.description = "Updated".to_string();
        }

        let id_a = db.upsert_job(&a).await?.id();
        let id_a2 = db.upsert_job(&a2).await?.id();
        assert_eq!(id_a, id_a2, "same external_id should update existing row");

        let found = db.get_job(id_a).await?.expect("job exists");
        assert_eq!(found.title, "Senior Rust Dev");
        if let Data::Upwork { ref detail } = found.raw {
            assert_eq!(detail.description, "Updated");
        }
        Ok(())
    }

    #[tokio::test]
    async fn test_raw_roundtrip_upwork() -> Result<()> {
        let tmp = temp_db();
        let db = Db::open(tmp.path()).await?;

        let detail = UpworkJobDetail {
            proposals: "5 to 10".to_string(),
            last_viewed: None,
            interviewing: "1".to_string(),
            invites_sent: "3".to_string(),
            unanswered_invites: "0".to_string(),
            description: "Build a Rust API".to_string(),
            exact_budget: "$50-$100/hr".to_string(),
            experience_level: "Expert".to_string(),
            hires: "0".to_string(),
            project_type: "Ongoing project".to_string(),
            duration: "1 to 3 months".to_string(),
            hours_per_week: "Less than 30 hrs/week".to_string(),
            tags: vec!["rust".to_string(), "api".to_string()],
            posted_at: chrono::Utc::now(),
        };
        let job = NewJob {
            platform: Platform::Upwork,
            external_id: "uw-99".to_string(),
            title: "Rust Backend".to_string(),
            url: "https://upwork.com/jobs/uw-99".to_string(),
            budget: Some("$5000".to_string()),
            tags: vec!["rust".to_string()],
            raw: Data::Upwork {
                detail: detail.clone(),
            },
            company: None,
            created_at: chrono::Utc::now(),
            remote: true,
        };

        let id = db.upsert_job(&job).await?.id();
        let found = db.get_job(id).await?.expect("job exists");

        assert!(matches!(found.raw, Data::Upwork { .. }));
        if let Data::Upwork { detail: d } = found.raw {
            assert_eq!(d.proposals, detail.proposals);
            assert_eq!(d.exact_budget, detail.exact_budget);
            assert_eq!(d.experience_level, detail.experience_level);
            assert_eq!(d.tags, detail.tags);
            assert_eq!(d.posted_at, detail.posted_at);
        }
        Ok(())
    }

    #[tokio::test]
    async fn test_raw_roundtrip_nofluffjobs() -> Result<()> {
        let tmp = temp_db();
        let db = Db::open(tmp.path()).await?;

        let detail = NoFluffJobDetail {
            company: "Acme Corp".to_string(),
            seniority: "Senior".to_string(),
            locations: vec!["Warsaw".to_string(), "Berlin".to_string()],
            must_have: vec!["rust".to_string(), "docker".to_string()],
            description: "Build backend".to_string(),
            requirements: "5+ years Rust".to_string(),
            nice_to_have: "Cool project".to_string(),
            offer_valid_until: "2026-12-31".to_string(),
            languages: vec!["en".to_string()],
            posted_at: chrono::Utc::now(),
            employment_type: Some("b2b".to_string()),
        };
        let job = NewJob {
            platform: Platform::NoFluffJobs,
            external_id: "nf-88".to_string(),
            title: "Senior Rust".to_string(),
            url: "https://nofluffjobs.com/job/nf-88".to_string(),
            budget: Some("8000 EUR".to_string()),
            tags: vec!["rust".to_string(), "remote".to_string()],
            raw: Data::Nofluffjobs {
                detail: detail.clone(),
            },
            company: None,
            created_at: chrono::Utc::now(),
            remote: true,
        };

        let id = db.upsert_job(&job).await?.id();
        let found = db.get_job(id).await?.expect("job exists");

        assert!(matches!(found.raw, Data::Nofluffjobs { .. }));
        if let Data::Nofluffjobs { detail: d } = found.raw {
            assert_eq!(d.company, detail.company);
            assert_eq!(d.locations, detail.locations);
            assert_eq!(d.must_have, detail.must_have);
        }
        Ok(())
    }

    #[tokio::test]
    async fn test_raw_roundtrip_other() -> Result<()> {
        let tmp = temp_db();
        let db = Db::open(tmp.path()).await?;

        let detail = crate::models::OtherJobDetail {
            company: Some("Acme".to_string()),
            description: "Build a Rust trading system".to_string(),
        };
        let job = NewJob {
            platform: Platform::Other,
            external_id: "other-1".to_string(),
            title: "Rust Engineer".to_string(),
            url: "https://example.com/jobs/other-1".to_string(),
            budget: None,
            tags: vec![],
            raw: Data::Other {
                detail: detail.clone(),
            },
            company: detail.company.clone(),
            created_at: chrono::Utc::now(),
            remote: true,
        };

        let id = db.upsert_job(&job).await?.id();
        let found = db.get_job(id).await?.expect("job exists");

        assert_eq!(found.platform, Platform::Other);
        assert_eq!(found.company.as_deref(), Some("Acme"));
        assert!(matches!(found.raw, Data::Other { .. }));
        if let Data::Other { detail: d } = found.raw {
            assert_eq!(d.company, detail.company);
            assert_eq!(d.description, detail.description);
        }
        Ok(())
    }

    #[tokio::test]
    async fn test_stats() -> Result<()> {
        let tmp = temp_db();
        let db = Db::open(tmp.path()).await?;

        let _ = db
            .upsert_job(&test_job(Platform::Upwork, "u1", "A"))
            .await?
            .id();
        let _ = db
            .upsert_job(&test_job(Platform::Upwork, "u2", "B"))
            .await?
            .id();
        let _ = db
            .upsert_job(&test_job(Platform::NoFluffJobs, "n1", "C"))
            .await?
            .id();

        let stats = db.stats().await?;
        assert_eq!(stats.total, 3);
        Ok(())
    }

    #[tokio::test]
    async fn test_delete_job_cascades_to_reactions() -> Result<()> {
        let tmp = temp_db();
        let db = Db::open(tmp.path()).await?;

        let job = test_job(Platform::Upwork, "del-cascade", "Delete me");
        let id = db.upsert_job(&job).await?.id();
        db.set_applied(id, Some("note"), chrono::Utc::now()).await?;

        let before = db.get_job(id).await?;
        assert!(before.is_some());

        let deleted = db.delete_jobs(&[id]).await?;
        assert_eq!(deleted, 1);

        let after = db.get_job(id).await?;
        assert!(after.is_none());

        let reaction_count: i64 =
            sqlx::query_scalar!("SELECT COUNT(*) FROM reactions WHERE job_id = ?1", id)
                .fetch_one(&db.pool)
                .await?;
        assert_eq!(reaction_count, 0);

        Ok(())
    }

    #[tokio::test]
    async fn test_sync_likes_updates_existing_ignores_missing() -> Result<()> {
        let source_tmp = temp_db();
        let target_tmp = temp_db();
        let source = Db::open(source_tmp.path()).await?;
        let target = Db::open(target_tmp.path()).await?;

        let a = test_job(Platform::Upwork, "a", "A");
        let b = test_job(Platform::Upwork, "b", "B");
        let c = test_job(Platform::Upwork, "c", "C");
        let d = test_job(Platform::NoFluffJobs, "d", "D");

        let id_a = source.upsert_job(&a).await?.id();
        let id_b = source.upsert_job(&b).await?.id();
        let _id_c = source.upsert_job(&c).await?.id();
        let _id_d = source.upsert_job(&d).await?.id();
        source.set_rating(&[id_a], Rating::Liked).await?;
        source.set_rating(&[id_b], Rating::Disliked).await?;

        // Target has A, B, C; lacks D.
        let target_a = target.upsert_job(&a).await?.id();
        let target_b = target.upsert_job(&b).await?.id();
        let _ = target.upsert_job(&c).await?.id();
        target
            .set_rating(&[target_a, target_b], Rating::Liked)
            .await?;

        let synced = target
            .sync_likes(
                source_tmp
                    .path()
                    .to_str()
                    .ok_or(anyhow::anyhow!("invalid temp path"))?,
            )
            .await?;
        assert_eq!(synced, 2);

        let jobs = target.list_jobs(None, Sort::Created, 100).await?;
        let find = |ext_id: &str| jobs.iter().find(|j| j.external_id == ext_id).unwrap();
        assert_eq!(find("a").rating, Rating::Liked);
        assert_eq!(find("b").rating, Rating::Disliked);
        assert_eq!(find("c").rating, Rating::Neutral);

        Ok(())
    }

    #[tokio::test]
    async fn test_has_similar_hackernews_post() -> Result<()> {
        use crate::models::HackerNewsJobDetail;

        let tmp = temp_db();
        let db = Db::open(tmp.path()).await?;

        let job = |ext: &str, company: &str, role: &str, days_ago: i64| NewJob {
            platform: Platform::Hackernews,
            external_id: ext.to_string(),
            title: format!("{company} | {role}"),
            url: format!("https://news.ycombinator.com/item?id={ext}"),
            budget: None,
            tags: vec![],
            raw: Data::Hackernews {
                detail: HackerNewsJobDetail {
                    author: "whoishiring".to_string(),
                    author_threads_url: "https://news.ycombinator.com/threads?id=whoishiring"
                        .to_string(),
                    company: Some(company.to_string()),
                    role: Some(role.to_string()),
                    location: None,
                    description: String::new(),
                },
            },
            company: None,
            created_at: chrono::Utc::now() - chrono::Duration::days(days_ago),
            remote: true,
        };

        let _ = db
            .upsert_job(&job("hn-1", "Acme", "Senior Rust Engineer", 70))
            .await?
            .id();

        let since = chrono::Utc::now() - chrono::Duration::days(90);
        let similar = db
            .has_similar_hackernews_post("Acme", "Senior Rust Engineer", since)
            .await?;
        assert!(similar, "should find similar post after cutoff");

        let different_role = db
            .has_similar_hackernews_post("Acme", "Frontend Engineer", since)
            .await?;
        assert!(!different_role, "different role is not a duplicate");

        let outside_cutoff = chrono::Utc::now() - chrono::Duration::days(30);
        let outside = db
            .has_similar_hackernews_post("Acme", "Senior Rust Engineer", outside_cutoff)
            .await?;
        assert!(!outside, "post before cutoff is not a duplicate");

        Ok(())
    }

    #[tokio::test]
    async fn test_list_jobs_filtered_recency() -> Result<()> {
        let tmp = temp_db();
        let db = Db::open(tmp.path()).await?;

        let fresh = test_job(Platform::Upwork, "fresh", "Fresh");
        let mut old = test_job(Platform::Upwork, "old", "Old");
        old.created_at = chrono::Utc::now() - chrono::Duration::days(40);
        let _ = db.upsert_job(&fresh).await?;
        let _ = db.upsert_job(&old).await?;

        let last_7 = db
            .filter_jobs_paginated(
                &JobFilter {
                    recency: Some(7),
                    ..Default::default()
                },
                Sort::Created,
                10,
                0,
            )
            .await?;
        assert_eq!(last_7.items.len(), 1);
        assert_eq!(last_7.items[0].title, "Fresh");
        assert_eq!(last_7.total, 1);

        let last_31 = db
            .filter_jobs_paginated(
                &JobFilter {
                    recency: Some(31),
                    ..Default::default()
                },
                Sort::Created,
                10,
                0,
            )
            .await?;
        assert_eq!(last_31.items.len(), 1);

        let none = db
            .filter_jobs_paginated(&JobFilter::default(), Sort::Created, 10, 0)
            .await?;
        assert_eq!(none.items.len(), 2);

        Ok(())
    }

    #[tokio::test]
    async fn test_list_jobs_filtered_applied() -> Result<()> {
        let tmp = temp_db();
        let db = Db::open(tmp.path()).await?;

        let id1 = db
            .upsert_job(&test_job(Platform::Upwork, "u1", "Applied"))
            .await?
            .id();
        let _ = db
            .upsert_job(&test_job(Platform::Upwork, "u2", "Not applied"))
            .await?
            .id();
        db.set_applied(id1, None, chrono::Utc::now()).await?;

        let applied = db
            .filter_jobs_paginated(
                &JobFilter {
                    platform: Some(Platform::Upwork),
                    applied: Some(true),
                    ..Default::default()
                },
                Sort::Created,
                10,
                0,
            )
            .await?;
        assert_eq!(applied.items.len(), 1);
        assert_eq!(applied.items[0].title, "Applied");

        let not_applied = db
            .filter_jobs_paginated(
                &JobFilter {
                    platform: Some(Platform::Upwork),
                    applied: Some(false),
                    ..Default::default()
                },
                Sort::Created,
                10,
                0,
            )
            .await?;
        assert_eq!(not_applied.items.len(), 1);
        assert_eq!(not_applied.items[0].title, "Not applied");

        let all = db
            .filter_jobs_paginated(
                &JobFilter {
                    platform: Some(Platform::Upwork),
                    ..Default::default()
                },
                Sort::Created,
                10,
                0,
            )
            .await?;
        assert_eq!(all.items.len(), 2);

        Ok(())
    }

    #[tokio::test]
    async fn test_filter_jobs_paginated_applied_sort_order() -> Result<()> {
        let tmp = temp_db();
        let db = Db::open(tmp.path()).await?;

        let id1 = db
            .upsert_job(&test_job(Platform::Upwork, "u1", "First"))
            .await?
            .id();
        let id2 = db
            .upsert_job(&test_job(Platform::Upwork, "u2", "Second"))
            .await?
            .id();
        let _ = db
            .upsert_job(&test_job(Platform::Upwork, "u3", "Unapplied"))
            .await?
            .id();
        let base = chrono::Utc::now();
        db.set_applied(id1, None, base - chrono::Duration::hours(2))
            .await?;
        db.set_applied(id2, None, base - chrono::Duration::hours(1))
            .await?;

        let filter = JobFilter {
            applied: Some(true),
            ..Default::default()
        };
        let page1 = db
            .filter_jobs_paginated(&filter, Sort::Applied, 1, 0)
            .await?;
        assert_eq!(page1.total, 2);
        assert_eq!(
            page1.items.iter().map(|j| j.id).collect::<Vec<_>>(),
            vec![id2]
        );
        let page2 = db
            .filter_jobs_paginated(&filter, Sort::Applied, 1, 1)
            .await?;
        assert_eq!(
            page2.items.iter().map(|j| j.id).collect::<Vec<_>>(),
            vec![id1]
        );

        Ok(())
    }

    #[tokio::test]
    async fn test_filter_jobs_paginated_applied_sort_uses_covering_index() -> Result<()> {
        use sqlx::Row;

        let tmp = temp_db();
        let db = Db::open(tmp.path()).await?;

        let sql = format!(
            "EXPLAIN QUERY PLAN {}",
            Db::filter_jobs_ids_sql(Sort::Applied)
        );
        let rows = sqlx::query(&sql)
            .bind(None::<Platform>)
            .bind(None::<Rating>)
            .bind(Some(true))
            .bind(None::<bool>)
            .bind(None::<u32>)
            .bind(10_i64)
            .bind(0_i64)
            .fetch_all(&db.pool)
            .await?;
        let plan = rows
            .iter()
            .map(|r| r.get::<String, _>("detail"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            plan.contains("SCAN j USING COVERING INDEX idx_jobs_created_filter_cover"),
            "expected covering index scan, got:\n{plan}"
        );

        Ok(())
    }

    #[tokio::test]
    async fn test_list_jobs_filtered_rating() -> Result<()> {
        let tmp = temp_db();
        let db = Db::open(tmp.path()).await?;

        let id_liked = db
            .upsert_job(&test_job(Platform::Upwork, "liked", "Liked"))
            .await?
            .id();
        let id_disliked = db
            .upsert_job(&test_job(Platform::Upwork, "disliked", "Disliked"))
            .await?
            .id();
        let id_neutral = db
            .upsert_job(&test_job(Platform::Upwork, "neutral", "Neutral"))
            .await?
            .id();
        db.set_rating(&[id_liked], Rating::Liked).await?;
        db.set_rating(&[id_disliked], Rating::Disliked).await?;
        db.set_rating(&[id_neutral], Rating::Neutral).await?;

        let liked = db
            .filter_jobs_paginated(
                &JobFilter {
                    platform: Some(Platform::Upwork),
                    rating: Some(Rating::Liked),
                    ..Default::default()
                },
                Sort::Created,
                10,
                0,
            )
            .await?;
        assert_eq!(liked.items.len(), 1);
        assert_eq!(liked.items[0].title, "Liked");

        let disliked = db
            .filter_jobs_paginated(
                &JobFilter {
                    platform: Some(Platform::Upwork),
                    rating: Some(Rating::Disliked),
                    ..Default::default()
                },
                Sort::Created,
                10,
                0,
            )
            .await?;
        assert_eq!(disliked.items.len(), 1);
        assert_eq!(disliked.items[0].title, "Disliked");

        let neutral = db
            .filter_jobs_paginated(
                &JobFilter {
                    platform: Some(Platform::Upwork),
                    rating: Some(Rating::Neutral),
                    ..Default::default()
                },
                Sort::Created,
                10,
                0,
            )
            .await?;
        assert_eq!(neutral.items.len(), 1);
        assert_eq!(neutral.items[0].title, "Neutral");

        let all = db
            .filter_jobs_paginated(
                &JobFilter {
                    platform: Some(Platform::Upwork),
                    ..Default::default()
                },
                Sort::Created,
                10,
                0,
            )
            .await?;
        assert_eq!(all.items.len(), 3);

        Ok(())
    }

    #[tokio::test]
    async fn test_list_jobs_filtered_remote() -> Result<()> {
        let tmp = temp_db();
        let db = Db::open(tmp.path()).await?;

        let mut remote_job = test_job(Platform::Upwork, "remote-1", "Remote job");
        remote_job.remote = true;
        let mut onsite_job = test_job(Platform::Upwork, "onsite-1", "Onsite job");
        onsite_job.remote = false;

        let _ = db.upsert_job(&remote_job).await?.id();
        let _ = db.upsert_job(&onsite_job).await?.id();

        let remote = db
            .filter_jobs_paginated(
                &JobFilter {
                    platform: Some(Platform::Upwork),
                    remote: Some(true),
                    ..Default::default()
                },
                Sort::Created,
                10,
                0,
            )
            .await?;
        assert_eq!(remote.items.len(), 1);
        assert!(remote.items[0].remote);

        let onsite = db
            .filter_jobs_paginated(
                &JobFilter {
                    platform: Some(Platform::Upwork),
                    remote: Some(false),
                    ..Default::default()
                },
                Sort::Created,
                10,
                0,
            )
            .await?;
        assert_eq!(onsite.items.len(), 1);
        assert!(!onsite.items[0].remote);

        let all = db
            .filter_jobs_paginated(
                &JobFilter {
                    platform: Some(Platform::Upwork),
                    ..Default::default()
                },
                Sort::Created,
                10,
                0,
            )
            .await?;
        assert_eq!(all.items.len(), 2);

        Ok(())
    }

    #[tokio::test]
    async fn test_get_jobs_preserves_order() -> Result<()> {
        let tmp = temp_db();
        let db = Db::open(tmp.path()).await?;

        let id1 = db
            .upsert_job(&test_job(Platform::Upwork, "order1", "A"))
            .await?
            .id();
        let id2 = db
            .upsert_job(&test_job(Platform::Upwork, "order2", "B"))
            .await?
            .id();
        let id3 = db
            .upsert_job(&test_job(Platform::Upwork, "order3", "C"))
            .await?
            .id();

        let jobs = db.get_jobs(&[id3, id1, id2]).await?;
        assert_eq!(jobs.len(), 3);
        assert_eq!(jobs[0].id, id3);
        assert_eq!(jobs[1].id, id1);
        assert_eq!(jobs[2].id, id2);

        Ok(())
    }

    #[tokio::test]
    async fn test_get_unvectorized_job_ids() -> Result<()> {
        let tmp = temp_db();
        let db = Db::open(tmp.path()).await?;

        let id1 = db
            .upsert_job(&test_job(Platform::Upwork, "u1", "A"))
            .await?
            .id();
        let id2 = db
            .upsert_job(&test_job(Platform::Upwork, "u2", "B"))
            .await?
            .id();
        let id3 = db
            .upsert_job(&test_job(Platform::Upwork, "u3", "C"))
            .await?
            .id();

        db.mark_vectorized(&[id1]).await?;

        let ids = db.get_unvectorized_job_ids(10).await?;
        assert!(ids.contains(&id2));
        assert!(ids.contains(&id3));
        assert!(!ids.contains(&id1));

        db.reset_vectorized().await?;
        let ids = db.get_unvectorized_job_ids(10).await?;
        assert!(ids.contains(&id1));
        assert!(ids.contains(&id2));
        assert!(ids.contains(&id3));

        Ok(())
    }

    #[tokio::test]
    async fn test_filter_job_ids() -> Result<()> {
        let tmp = temp_db();
        let db = Db::open(tmp.path()).await?;

        let id1 = db
            .upsert_job(&test_job(Platform::Upwork, "u1", "A"))
            .await?
            .id();
        let id2 = db
            .upsert_job(&test_job(Platform::NoFluffJobs, "n1", "B"))
            .await?
            .id();

        db.mark_vectorized(&[id1, id2]).await?;

        let upwork = db
            .filter_vectorized_job_ids(&JobFilter {
                platform: Some(Platform::Upwork),
                ..Default::default()
            })
            .await?;
        assert_eq!(upwork, vec![id1]);

        let all = db.filter_vectorized_job_ids(&JobFilter::default()).await?;
        assert_eq!(all.len(), 2);
        assert!(all.contains(&id2));

        Ok(())
    }

    #[tokio::test]
    async fn test_set_remote_persists_across_upsert() -> Result<()> {
        let tmp = temp_db();
        let db = Db::open(tmp.path()).await?;

        let job = test_job(Platform::Upwork, "r1", "Rust Dev");
        let id = db.upsert_job(&job).await?.id();
        assert!(db.get_job(id).await?.expect("job").remote);

        assert_eq!(db.set_remote(&[id, 999_999], false).await?, vec![id]);
        assert!(matches!(
            db.upsert_job(&job).await?,
            UpsertResult::Updated(_)
        ));
        assert!(!db.get_job(id).await?.expect("job").remote);

        db.set_remote(&[id], true).await?;
        assert!(db.get_job(id).await?.expect("job").remote);

        Ok(())
    }

    #[tokio::test]
    async fn test_set_remote_filters_use_edited_value() -> Result<()> {
        let tmp = temp_db();
        let db = Db::open(tmp.path()).await?;

        let id1 = db
            .upsert_job(&test_job(Platform::Upwork, "f1", "One"))
            .await?
            .id();
        let id2 = db
            .upsert_job(&test_job(Platform::LinkedIn, "f2", "Two"))
            .await?
            .id();
        db.set_remote(&[id1], false).await?;

        let not_remote = JobFilter {
            remote: Some(false),
            ..Default::default()
        };
        let page = db
            .filter_jobs_paginated(&not_remote, Sort::Created, 10, 0)
            .await?;
        assert_eq!(page.total, 1);
        assert_eq!(page.items[0].id, id1);

        let remote = JobFilter {
            remote: Some(true),
            ..Default::default()
        };
        let page = db
            .filter_jobs_paginated(&remote, Sort::Created, 10, 0)
            .await?;
        assert_eq!(page.total, 1);
        assert_eq!(page.items[0].id, id2);

        Ok(())
    }

    #[tokio::test]
    async fn test_set_note_requires_applied() -> Result<()> {
        let tmp = temp_db();
        let db = Db::open(tmp.path()).await?;

        let id = db
            .upsert_job(&test_job(Platform::Upwork, "n1", "Rust"))
            .await?
            .id();
        assert!(db.set_note(id, "nope").await.is_err());

        db.set_applied(id, Some("old"), chrono::Utc::now()).await?;
        let applied_at = db.get_job(id).await?.expect("job").applied_at;

        db.set_note(id, "new").await?;
        let job = db.get_job(id).await?.expect("job");
        assert_eq!(job.note.as_deref(), Some("new"));
        assert_eq!(job.applied_at, applied_at);

        db.set_note(id, "").await?;
        assert!(db.get_job(id).await?.expect("job").note.is_none());

        Ok(())
    }
}
