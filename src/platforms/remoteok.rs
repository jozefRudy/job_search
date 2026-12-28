use super::html;
use crate::browser::BrowserManager;
use crate::db::{Db, UpsertResult};
use crate::language::LanguageService;
use crate::models::{Data, NewJob, Platform, RemoteokJobDetail, classify_language};
use crate::platforms::{FetchState, PlatformClient};
use crate::term::CursorGuard;
use anyhow::{Context, Result, bail};
use async_trait::async_trait;
use chromiumoxide::browser::Browser;
use chrono::{DateTime, Utc};
use reqwest::Client;
use serde::Deserialize;
use std::time::Duration;
use tokio::time::sleep;

pub const API_URL: &str = "https://remoteok.com/api";
const MAX_JOB_AGE_DAYS: i64 = 31;
const USER_AGENT: &str = "Mozilla/5.0 (compatible; JobSearch/1.0)";

#[derive(Debug, Clone, Default, Deserialize)]
pub struct RawRemoteOkEntry {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub position: String,
    #[serde(default)]
    pub company: String,
    #[serde(default)]
    pub company_logo: String,
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub salary_min: i64,
    #[serde(default)]
    pub salary_max: i64,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub apply_url: String,
}

fn parse_datetime(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).map_or_else(|_| Utc::now(), |d| d.with_timezone(&Utc))
}

#[must_use]
pub fn raw_to_job(raw: &RawRemoteOkEntry) -> NewJob {
    let posted_at = parse_datetime(&raw.date);
    let description = html::html_to_md(&raw.description).unwrap_or_default();
    let salary = (raw.salary_min > 0 || raw.salary_max > 0)
        .then(|| format!("${} - ${}", raw.salary_min, raw.salary_max));

    NewJob {
        platform: Platform::Remoteok,
        external_id: raw.id.clone(),
        title: raw.position.clone(),
        url: raw.url.clone(),
        budget: salary.clone(),
        tags: raw.tags.clone(),
        raw: Data::Remoteok {
            detail: RemoteokJobDetail {
                company: raw.company.clone(),
                company_logo: (!raw.company_logo.is_empty()).then(|| raw.company_logo.clone()),
                location: raw.location.clone(),
                tags: raw.tags.clone(),
                slug: raw.slug.clone(),
                description,
                salary,
                apply_url: raw.apply_url.clone(),
                posted_at,
            },
        },
        company: (!raw.company.is_empty()).then(|| raw.company.clone()),
        created_at: posted_at,
        remote: true,
    }
}

pub struct RemoteokScraper {
    client: Client,
    lang: LanguageService,
}

impl RemoteokScraper {
    #[must_use]
    pub fn new(lang: LanguageService) -> Self {
        Self {
            client: Client::builder()
                .user_agent(USER_AGENT)
                .build()
                .unwrap_or_else(|_| Client::new()),
            lang,
        }
    }

    async fn fetch_page(&self, url: &str) -> Result<Vec<RawRemoteOkEntry>> {
        let response = self
            .client
            .get(url)
            .header("Accept", "application/json")
            .send()
            .await
            .context("remoteok request failed")?;
        if !response.status().is_success() {
            bail!("remoteok request failed with status {}", response.status());
        }
        response
            .json()
            .await
            .context("failed to parse remoteok response")
    }

    pub async fn fetch(&self, db: &Db, url: &str, pause_ms: u64) -> Result<FetchState> {
        let mut state = FetchState::new();
        let _guard = CursorGuard::new();
        let cutoff = Utc::now() - chrono::Duration::days(MAX_JOB_AGE_DAYS);
        let entries = self.fetch_page(url).await?;

        for raw in &entries {
            if raw.id.is_empty()
                || raw.position.is_empty()
                || raw.url.is_empty()
                || parse_datetime(&raw.date) < cutoff
            {
                state.inc_skipped();
            } else if db
                .job_updated_at(&Platform::Remoteok, &raw.id)
                .await?
                .is_some()
            {
                state.inc_existing();
            } else if db.is_rejected(&Platform::Remoteok, &raw.id).await? {
                state.inc_skipped();
            } else {
                sleep(Duration::from_millis(pause_ms)).await;
                let job = raw_to_job(raw);
                if classify_language(&self.lang, &job).await? {
                    match db.upsert_job(&job).await? {
                        UpsertResult::New(_) => state.inc_new(),
                        UpsertResult::Updated(_) => state.inc_existing(),
                        UpsertResult::Duplicate(_) => {
                            state.inc_existing();
                            db.mark_rejected(&Platform::Remoteok, &raw.id, "duplicate")
                                .await?;
                        }
                    }
                } else {
                    state.inc_skipped();
                    db.mark_rejected(&Platform::Remoteok, &raw.id, "non_english")
                        .await?;
                }
            }
            eprint!("{}", state.progress_line(None, &raw.position));
        }
        Ok(state)
    }
}

impl Default for RemoteokScraper {
    fn default() -> Self {
        Self::new(LanguageService::new())
    }
}

#[async_trait]
impl PlatformClient for RemoteokScraper {
    fn name(&self) -> &'static str {
        "remoteok"
    }

    async fn fetch_with_browser(
        &self,
        _browser: &Browser,
        db: &Db,
        url: &str,
        pause_ms: u64,
    ) -> Result<FetchState> {
        self.fetch(db, url, pause_ms).await
    }

    async fn fetch_with_manager(
        &self,
        _manager: &BrowserManager,
        db: &Db,
        url: &str,
        pause_ms: u64,
    ) -> Result<FetchState> {
        self.fetch(db, url, pause_ms).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RESPONSE_JSON: &str = r#"[
        {"last_updated": 1798329609, "legal": "API Terms of Service"},
        {
            "id": "1139538",
            "slug": "remote-content-orchestrator-mission-inbox-1139538",
            "position": "Content Orchestrator",
            "company": "Mission Inbox",
            "company_logo": "https://remoteok.com/logo.png",
            "location": "Worldwide",
            "tags": ["design", "saas", "full time"],
            "description": "<p>Own <strong>content</strong> end to end.</p>",
            "date": "2026-12-27T00:00:09+00:00",
            "salary_min": 24000,
            "salary_max": 24000,
            "url": "https://remoteok.com/remote-jobs/remote-content-orchestrator-mission-inbox-1139538",
            "apply_url": "https://remoteok.com/remote-jobs/remote-content-orchestrator-mission-inbox-1139538"
        }
    ]"#;

    #[test]
    fn response_skips_legal_and_maps_fields() {
        let entries: Vec<RawRemoteOkEntry> =
            serde_json::from_str(RESPONSE_JSON).expect("response fixture parses");
        assert_eq!(entries.len(), 2);
        assert!(entries[0].id.is_empty(), "legal entry has no id");

        let job = raw_to_job(&entries[1]);
        assert_eq!(job.platform, Platform::Remoteok);
        assert_eq!(job.external_id, "1139538");
        assert_eq!(job.title, "Content Orchestrator");
        assert_eq!(
            job.url,
            "https://remoteok.com/remote-jobs/remote-content-orchestrator-mission-inbox-1139538"
        );
        assert_eq!(job.company.as_deref(), Some("Mission Inbox"));
        assert_eq!(job.tags, vec!["design", "saas", "full time"]);
        assert_eq!(job.budget.as_deref(), Some("$24000 - $24000"));
        assert!(job.remote);
        assert_eq!(job.created_at.to_rfc3339(), "2026-12-27T00:00:09+00:00");

        let Data::Remoteok { detail } = &job.raw else {
            panic!("expected remoteok detail");
        };
        assert_eq!(detail.company, "Mission Inbox");
        assert_eq!(
            detail.company_logo.as_deref(),
            Some("https://remoteok.com/logo.png")
        );
        assert_eq!(detail.location, "Worldwide");
        assert_eq!(detail.salary.as_deref(), Some("$24000 - $24000"));
        assert!(detail.description.contains("content"));
        assert!(!detail.description.contains("<strong>"));
        assert_eq!(job.raw.company().as_deref(), Some("Mission Inbox"));
        assert!(job.advert_text().contains("content"));
    }

    #[test]
    fn missing_salary_maps_to_none() {
        let mut raw = RawRemoteOkEntry {
            id: "1".to_string(),
            position: "Engineer".to_string(),
            url: "https://remoteok.com/jobs/1".to_string(),
            ..RawRemoteOkEntry::default()
        };
        assert_eq!(raw_to_job(&raw).budget, None);
        raw.salary_min = 26;
        raw.salary_max = 32;
        assert_eq!(raw_to_job(&raw).budget.as_deref(), Some("$26 - $32"));
    }
}
