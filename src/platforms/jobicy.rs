use super::html;
use crate::browser::BrowserManager;
use crate::db::{Db, UpsertResult};
use crate::language::LanguageService;
use crate::models::{Data, JobicyJobDetail, NewJob, Platform, classify_language};
use crate::platforms::{FetchState, PlatformClient};
use crate::term::CursorGuard;
use anyhow::{Context, Result, bail};
use async_trait::async_trait;
use chromiumoxide::browser::Browser;
use chrono::{DateTime, Utc};
use reqwest::Client;
use serde::Deserialize;
use std::collections::HashSet;
use std::time::Duration;
use tokio::time::sleep;

const MAX_JOB_AGE_DAYS: i64 = 31;
const USER_AGENT: &str = "Mozilla/5.0 (compatible; JobSearch/1.0)";

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawJobicyJob {
    pub id: i64,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub job_slug: String,
    #[serde(default)]
    pub job_title: String,
    #[serde(default)]
    pub company_slug: String,
    #[serde(default)]
    pub company_name: String,
    #[serde(default)]
    pub company_logo: Option<String>,
    #[serde(default)]
    pub job_industry: Vec<String>,
    #[serde(default)]
    pub job_type: Vec<String>,
    #[serde(default)]
    pub job_level: String,
    #[serde(default)]
    pub job_geo: String,
    #[serde(default)]
    pub job_excerpt: String,
    #[serde(default)]
    pub job_description: String,
    #[serde(default)]
    pub pub_date: String,
    #[serde(default)]
    pub expiry_date: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobicyResponse {
    #[serde(default)]
    pub jobs: Vec<RawJobicyJob>,
    #[serde(default)]
    pub job_count: usize,
    #[serde(default)]
    pub next_cursor: Option<String>,
    #[serde(default)]
    pub has_more: bool,
}

fn parse_datetime(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).map_or_else(|_| Utc::now(), |d| d.with_timezone(&Utc))
}

fn parse_optional_datetime(s: Option<&str>) -> Option<DateTime<Utc>> {
    s.filter(|s| !s.is_empty())
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|d| d.with_timezone(&Utc))
}

#[must_use]
pub fn raw_to_job(raw: &RawJobicyJob) -> NewJob {
    let posted_at = parse_datetime(&raw.pub_date);
    let description = html::html_to_md(&raw.job_description).unwrap_or_default();
    let tags = raw
        .job_industry
        .iter()
        .chain(raw.job_type.iter())
        .cloned()
        .collect();

    NewJob {
        platform: Platform::Jobicy,
        external_id: raw.id.to_string(),
        title: raw.job_title.clone(),
        url: raw.url.clone(),
        budget: None,
        tags,
        raw: Data::Jobicy {
            detail: JobicyJobDetail {
                company: raw.company_name.clone(),
                company_slug: raw.company_slug.clone(),
                company_logo: raw.company_logo.clone(),
                industry: raw.job_industry.clone(),
                job_type: raw.job_type.clone(),
                level: raw.job_level.clone(),
                geo: raw.job_geo.clone(),
                excerpt: raw.job_excerpt.clone(),
                description,
                posted_at,
                expiry_date: parse_optional_datetime(raw.expiry_date.as_deref()),
            },
        },
        company: (!raw.company_name.is_empty()).then_some(raw.company_name.clone()),
        created_at: posted_at,
        remote: true,
    }
}

pub fn cursor_url(url: &str, cursor: Option<&str>) -> Result<String> {
    let mut parsed = url::Url::parse(url)?;
    let host = parsed.host_str().unwrap_or_default();
    if host != "jobicy.com" && !host.ends_with(".jobicy.com") {
        bail!("Jobicy URL must be on jobicy.com");
    }
    let pairs: Vec<(String, String)> = parsed
        .query_pairs()
        .filter(|(k, _)| k != "cursor")
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    parsed.set_query(None);
    {
        let mut query = parsed.query_pairs_mut();
        for (key, value) in &pairs {
            query.append_pair(key, value);
        }
        if let Some(cursor) = cursor {
            query.append_pair("cursor", cursor);
        }
    }
    Ok(parsed.into())
}

pub struct JobicyScraper {
    client: Client,
    lang: LanguageService,
}

impl JobicyScraper {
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

    async fn fetch_page(&self, url: &str) -> Result<JobicyResponse> {
        let response = self
            .client
            .get(url)
            .header("Accept", "application/json")
            .send()
            .await
            .context("jobicy request failed")?;
        if !response.status().is_success() {
            bail!("jobicy request failed with status {}", response.status());
        }
        response
            .json()
            .await
            .context("failed to parse jobicy response")
    }

    pub async fn fetch(&self, db: &Db, url: &str, pause_ms: u64) -> Result<FetchState> {
        let mut state = FetchState::new();
        let _guard = CursorGuard::new();
        let cutoff = Utc::now() - chrono::Duration::days(MAX_JOB_AGE_DAYS);
        let mut cursor: Option<String> = None;
        let mut seen_cursors: HashSet<String> = HashSet::new();
        let mut seen_ids: HashSet<i64> = HashSet::new();

        loop {
            let page_url = cursor_url(url, cursor.as_deref())?;
            let response = self.fetch_page(&page_url).await?;
            if response.jobs.is_empty() {
                break;
            }

            for raw in &response.jobs {
                if !seen_ids.insert(raw.id) {
                    continue;
                }
                if raw.id <= 0
                    || raw.job_title.is_empty()
                    || raw.url.is_empty()
                    || parse_datetime(&raw.pub_date) < cutoff
                {
                    state.inc_skipped();
                } else {
                    let external_id = raw.id.to_string();
                    if db
                        .job_updated_at(&Platform::Jobicy, &external_id)
                        .await?
                        .is_some()
                    {
                        state.inc_existing();
                    } else if db.is_rejected(&Platform::Jobicy, &external_id).await? {
                        state.inc_skipped();
                    } else {
                        let job = raw_to_job(raw);
                        if classify_language(&self.lang, &job).await? {
                            match db.upsert_job(&job).await? {
                                UpsertResult::New(_) => state.inc_new(),
                                UpsertResult::Updated(_) => state.inc_existing(),
                                UpsertResult::Duplicate(_) => {
                                    state.inc_existing();
                                    db.mark_rejected(&Platform::Jobicy, &external_id, "duplicate")
                                        .await?;
                                }
                            }
                        } else {
                            state.inc_skipped();
                            db.mark_rejected(&Platform::Jobicy, &external_id, "non_english")
                                .await?;
                        }
                    }
                }
                eprint!("{}", state.progress_line(None, &raw.job_title));
            }

            let next = response
                .next_cursor
                .filter(|c| !c.is_empty() && Some(c) != cursor.as_ref());
            let Some(next) = next else {
                break;
            };
            if !response.has_more || !seen_cursors.insert(next.clone()) {
                break;
            }
            cursor = Some(next);
            sleep(Duration::from_millis(pause_ms)).await;
        }
        Ok(state)
    }
}

impl Default for JobicyScraper {
    fn default() -> Self {
        Self::new(LanguageService::new())
    }
}

#[async_trait]
impl PlatformClient for JobicyScraper {
    fn name(&self) -> &'static str {
        "jobicy"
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

    const RESPONSE_JSON: &str = r#"{
        "jobCount": 1,
        "hasMore": false,
        "nextCursor": null,
        "jobs": [{
            "id": 172172,
            "url": "https://jobicy.com/jobs/172172-senior-hypervisor-engineer-3",
            "jobSlug": "172172-senior-hypervisor-engineer-3",
            "jobTitle": "Senior Hypervisor Engineer",
            "companySlug": "nebius",
            "companyName": "Nebius",
            "companyLogo": "https://jobicy.com/logo.webp",
            "jobIndustry": ["Software Engineering"],
            "jobType": ["Full-Time"],
            "jobLevel": "Senior",
            "jobGeo": "Europe",
            "jobExcerpt": "Short excerpt",
            "jobDescription": "<p>Build <strong>great</strong> systems.</p>",
            "pubDate": "2026-12-27T13:37:29+00:00",
            "expiryDate": "2027-01-26T23:59:59+00:00"
        }]
    }"#;

    #[test]
    fn response_parses_and_maps_fields() {
        let response: JobicyResponse =
            serde_json::from_str(RESPONSE_JSON).expect("response fixture parses");
        assert_eq!(response.job_count, 1);
        assert_eq!(response.jobs.len(), 1);
        assert!(!response.has_more);
        assert!(response.next_cursor.is_none());

        let job = raw_to_job(&response.jobs[0]);
        assert_eq!(job.platform, Platform::Jobicy);
        assert_eq!(job.external_id, "172172");
        assert_eq!(job.title, "Senior Hypervisor Engineer");
        assert_eq!(
            job.url,
            "https://jobicy.com/jobs/172172-senior-hypervisor-engineer-3"
        );
        assert_eq!(job.tags, vec!["Software Engineering", "Full-Time"]);
        assert_eq!(job.company.as_deref(), Some("Nebius"));
        assert_eq!(job.created_at.to_rfc3339(), "2026-12-27T13:37:29+00:00");
        assert!(job.remote);
        let Data::Jobicy { detail } = &job.raw else {
            panic!("expected jobicy detail");
        };
        assert_eq!(detail.company, "Nebius");
        assert_eq!(detail.company_slug, "nebius");
        assert_eq!(detail.level, "Senior");
        assert_eq!(detail.geo, "Europe");
        assert_eq!(detail.industry, vec!["Software Engineering"]);
        assert_eq!(detail.job_type, vec!["Full-Time"]);
        assert_eq!(detail.excerpt, "Short excerpt");
        assert!(detail.description.contains("great"));
        assert!(!detail.description.contains("<strong>"));
        assert_eq!(
            detail.expiry_date.expect("expiry date").to_rfc3339(),
            "2027-01-26T23:59:59+00:00"
        );
        assert_eq!(job.raw.company().as_deref(), Some("Nebius"));
        assert!(job.advert_text().contains("great"));
    }

    fn query_pairs(url: &str) -> Vec<(String, String)> {
        url::Url::parse(url)
            .expect("valid url")
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect()
    }

    #[test]
    fn cursor_url_preserves_filters_and_replaces_cursor() {
        let url = "https://jobicy.com/api/v2/remote-jobs?count=50&geo=europe&industry=engineering,data-science";
        let first = cursor_url(url, Some("abc")).expect("cursor url builds");
        let pairs = query_pairs(&first);
        assert!(pairs.iter().any(|(k, v)| k == "count" && v == "50"));
        assert!(pairs.iter().any(|(k, v)| k == "geo" && v == "europe"));
        assert!(
            pairs
                .iter()
                .any(|(k, v)| k == "industry" && v == "engineering,data-science")
        );
        assert!(pairs.iter().any(|(k, v)| k == "cursor" && v == "abc"));

        let replaced = cursor_url(&first, Some("def")).expect("cursor url builds");
        let pairs = query_pairs(&replaced);
        assert_eq!(
            pairs.iter().filter(|(k, _)| k == "cursor").count(),
            1,
            "old cursor removed"
        );
        assert!(pairs.iter().any(|(k, v)| k == "cursor" && v == "def"));

        let without = cursor_url(&first, None).expect("cursor url builds");
        assert!(!query_pairs(&without).iter().any(|(k, _)| k == "cursor"));
    }

    #[test]
    fn cursor_url_rejects_foreign_host() {
        assert!(cursor_url("https://example.com/api/v2/remote-jobs", None).is_err());
    }
}
