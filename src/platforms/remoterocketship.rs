use crate::browser::{BrowserExt, wait_for_with_challenge_recovery};
use crate::db::{Db, UpsertResult};
use crate::language::LanguageService;
use crate::models::{Data, NewJob, Platform, RemoterocketshipJobDetail, classify_language};
use crate::platforms::{FetchState, PlatformClient};
use crate::term::CursorGuard;
use anyhow::{Result, bail};
use async_trait::async_trait;
use chromiumoxide::Page;
use chromiumoxide::browser::Browser;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use std::time::Duration;
use tokio::time::sleep;

const MAX_JOB_AGE_DAYS: i64 = 31;
const PAGE_SIZE: usize = 20;
const CHALLENGE_JS: &str =
    "document.title.includes('Just a moment') || !!document.querySelector('#cf-challenge-running')";
const READY_JS: &str = "!!document.getElementById('__NEXT_DATA__') || document.title.includes('404') || document.body?.innerText?.includes('could not be found')";
const NEXT_DATA_TEXT_JS: &str = "document.getElementById('__NEXT_DATA__')?.textContent ?? null";

#[derive(Debug, Clone, Deserialize)]
pub struct NextData<P> {
    props: Props<P>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Props<P> {
    page_props: P,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListingPageProps {
    #[serde(default)]
    initial_job_openings: Option<Vec<RawRemoterocketshipJob>>,
    #[serde(default)]
    initial_total_job_count: usize,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetailPageProps {
    job_opening: RawRemoterocketshipJob,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RawCompany {
    pub name: String,
    pub slug: String,
    #[serde(rename = "chatGPTDescription")]
    pub chat_gpt_description: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawSalaryRange {
    #[serde(default)]
    pub salary_human_readable_text: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawRemoterocketshipJob {
    pub id: i64,
    #[serde(rename = "created_at")]
    pub created_at: DateTime<Utc>,
    pub role_title: String,
    pub company: RawCompany,
    pub location: String,
    #[serde(default)]
    pub location_countries: Option<Vec<String>>,
    pub location_type: String,
    pub employment_type: String,
    #[serde(default)]
    pub tech_stack: Vec<String>,
    #[serde(default)]
    pub salary_range: Option<RawSalaryRange>,
    pub url: String,
    pub slug: String,
    #[serde(default)]
    pub role_description: Option<String>,
    #[serde(default)]
    pub role_requirements: Option<String>,
    #[serde(default)]
    pub benefits: Option<String>,
}

pub struct ListingPage {
    pub jobs: Vec<RawRemoterocketshipJob>,
    pub total: usize,
}

pub fn parse_listing(json: &str) -> Result<Option<ListingPage>> {
    let data: NextData<ListingPageProps> = serde_json::from_str(json)?;
    let page_props = data.props.page_props;
    Ok(page_props.initial_job_openings.map(|jobs| ListingPage {
        jobs,
        total: page_props.initial_total_job_count,
    }))
}

pub fn parse_detail(json: &str) -> Result<RawRemoterocketshipJob> {
    let data: NextData<DetailPageProps> = serde_json::from_str(json)?;
    Ok(data.props.page_props.job_opening)
}

fn salary_text(job: &RawRemoterocketshipJob) -> Option<String> {
    job.salary_range
        .as_ref()
        .and_then(|range| range.salary_human_readable_text.clone())
}

#[must_use]
pub fn public_url(job: &RawRemoterocketshipJob) -> String {
    format!(
        "https://www.remoterocketship.com/publicjobs/company/{}/jobs/{}/",
        job.company.slug, job.slug
    )
}

#[must_use]
pub fn hit_to_job(listing: &RawRemoterocketshipJob, detail: &RawRemoterocketshipJob) -> NewJob {
    NewJob {
        platform: Platform::Remoterocketship,
        external_id: listing.id.to_string(),
        title: listing.role_title.clone(),
        url: listing.url.clone(),
        budget: salary_text(listing),
        tags: listing.tech_stack.clone(),
        raw: Data::Remoterocketship {
            detail: RemoterocketshipJobDetail {
                company: detail.company.name.clone(),
                company_slug: detail.company.slug.clone(),
                company_description: detail
                    .company
                    .chat_gpt_description
                    .clone()
                    .unwrap_or_default(),
                location: detail.location.clone(),
                location_countries: detail.location_countries.clone().unwrap_or_default(),
                location_type: detail.location_type.clone(),
                employment_type: detail.employment_type.clone(),
                salary: salary_text(detail),
                tech_stack: detail.tech_stack.clone(),
                public_url: public_url(detail),
                description: detail.role_description.clone().unwrap_or_default(),
                requirements: detail.role_requirements.clone().unwrap_or_default(),
                benefits: detail.benefits.clone().unwrap_or_default(),
                posted_at: detail.created_at,
            },
        },
        company: Some(listing.company.name.clone()),
        created_at: listing.created_at,
        remote: listing.location_type == "remote",
    }
}

pub fn page_url(url: &str, page: u32) -> Result<String> {
    let mut parsed = url::Url::parse(url)?;
    let host = parsed.host_str().unwrap_or_default();
    if host != "remoterocketship.com" && !host.ends_with(".remoterocketship.com") {
        bail!("RemoteRocketship URL must be on remoterocketship.com");
    }
    if !parsed.path().starts_with("/jobs/") {
        bail!("RemoteRocketship URL must use /jobs/<input>/ path");
    }
    let params_without_page: Vec<(String, String)> = parsed
        .query_pairs()
        .filter(|(k, _)| k != "page" && k != "sort")
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    parsed
        .query_pairs_mut()
        .clear()
        .extend_pairs(params_without_page)
        .append_pair("sort", "DateAdded")
        .append_pair("page", &page.to_string());
    Ok(parsed.to_string())
}

pub struct RemoterocketshipScraper {
    lang: LanguageService,
}

impl RemoterocketshipScraper {
    #[must_use]
    pub fn new(lang: LanguageService) -> Self {
        Self { lang }
    }

    pub async fn fetch_page(&self, page: &Page, url: &str) -> Result<Option<ListingPage>> {
        let Some(json) = Self::load_next_data(page, url).await? else {
            return Ok(None);
        };
        parse_listing(&json)
    }

    pub async fn fetch_detail(&self, page: &Page, url: &str) -> Result<RawRemoterocketshipJob> {
        let Some(json) = Self::load_next_data(page, url).await? else {
            bail!("RemoteRocketship detail page missing __NEXT_DATA__: {url}");
        };
        parse_detail(&json)
    }

    async fn load_next_data(page: &Page, url: &str) -> Result<Option<String>> {
        page.goto(url).await?;
        let ready = wait_for_with_challenge_recovery(
            page,
            READY_JS,
            Some(CHALLENGE_JS),
            Some(60),
            Some(Duration::from_millis(500)),
            None,
        )
        .await?;
        if !ready {
            bail!("RemoteRocketship page did not load: {url}");
        }
        Ok(page.evaluate(NEXT_DATA_TEXT_JS).await?.into_value()?)
    }
}

#[async_trait]
impl PlatformClient for RemoterocketshipScraper {
    fn name(&self) -> &'static str {
        "remoterocketship"
    }

    async fn fetch_with_browser(
        &self,
        browser: &Browser,
        db: &Db,
        url: &str,
        pause_ms: u64,
    ) -> Result<FetchState> {
        let page = browser.new_blank_tab().await?;
        let mut state = FetchState::new();
        let _guard = CursorGuard::new();
        let cutoff = Utc::now() - chrono::Duration::days(MAX_JOB_AGE_DAYS);
        let mut page_num = 1u32;
        let mut previous_first_id = None;

        loop {
            let Some(listing) = self.fetch_page(&page, &page_url(url, page_num)?).await? else {
                break;
            };
            if listing.jobs.is_empty() {
                break;
            }
            let first_id = listing.jobs[0].id;
            if previous_first_id == Some(first_id) || listing.jobs[0].created_at < cutoff {
                break;
            }
            previous_first_id = Some(first_id);
            let is_last_page =
                listing.jobs.len() < PAGE_SIZE || page_num as usize * PAGE_SIZE >= listing.total;

            for hit in &listing.jobs {
                let external_id = hit.id.to_string();
                if hit.created_at < cutoff {
                    state.inc_skipped();
                } else if db
                    .job_updated_at(&Platform::Remoterocketship, &external_id)
                    .await?
                    .is_some()
                {
                    state.inc_existing();
                } else if db
                    .is_rejected(&Platform::Remoterocketship, &external_id)
                    .await?
                {
                    state.inc_skipped();
                } else {
                    sleep(Duration::from_millis(pause_ms)).await;
                    match self.fetch_detail(&page, &public_url(hit)).await {
                        Ok(detail) => {
                            let job = hit_to_job(hit, &detail);
                            if classify_language(&self.lang, &job).await? {
                                match db.upsert_job(&job).await? {
                                    UpsertResult::New(_) => state.inc_new(),
                                    UpsertResult::Updated(_) => state.inc_existing(),
                                    UpsertResult::Duplicate(_) => {
                                        state.inc_existing();
                                        db.mark_rejected(
                                            &Platform::Remoterocketship,
                                            &external_id,
                                            "duplicate",
                                        )
                                        .await?;
                                    }
                                }
                            } else {
                                state.inc_skipped();
                                db.mark_rejected(
                                    &Platform::Remoterocketship,
                                    &external_id,
                                    "non_english",
                                )
                                .await?;
                            }
                        }
                        Err(e) => {
                            eprintln!(
                                "\n    Warning: failed to fetch detail for {external_id}: {e}"
                            );
                        }
                    }
                }
                eprint!(
                    "{}",
                    state.progress_line(Some(listing.total), &hit.role_title)
                );
            }

            if is_last_page {
                break;
            }
            page_num += 1;
            sleep(Duration::from_millis(pause_ms)).await;
        }

        page.close().await.ok();
        Ok(state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LISTING_FIXTURE: &str = include_str!("remoterocketship/fixtures/listing.json");
    const DETAIL_FIXTURE: &str = include_str!("remoterocketship/fixtures/detail.json");

    #[test]
    fn listing_fixture_parses() {
        let page = parse_listing(LISTING_FIXTURE)
            .expect("listing fixture parses")
            .expect("listing page present");
        assert_eq!(page.total, 76);
        assert_eq!(page.jobs.len(), 2);
        assert_eq!(page.jobs[0].id, 21_195_316);
        assert_eq!(page.jobs[0].company.slug, "fundamental-tech");
        assert_eq!(page.jobs[0].location_type, "remote");
    }

    #[test]
    fn detail_fixture_parses_and_maps() {
        let page = parse_listing(LISTING_FIXTURE)
            .expect("listing fixture parses")
            .expect("listing page present");
        let detail = parse_detail(DETAIL_FIXTURE).expect("detail fixture parses");
        let job = hit_to_job(&page.jobs[0], &detail);
        assert_eq!(job.platform, Platform::Remoterocketship);
        assert_eq!(job.external_id, "21195316");
        assert_eq!(job.title, "Software Engineer, ML");
        assert_eq!(
            job.url,
            "https://jobs.ashbyhq.com/fundamental/55d5992b-a51d-46a8-b872-a3c00a9bba9b"
        );
        assert!(job.remote);
        let Data::Remoterocketship { detail } = &job.raw else {
            panic!("expected remoterocketship detail");
        };
        assert_eq!(detail.company, "Fundamental");
        assert_eq!(detail.location, "Spain");
        assert_eq!(detail.location_type, "remote");
        assert!(detail.description.starts_with("• Identify"));
        assert!(detail.requirements.contains("5+ years"));
        assert_eq!(
            detail.public_url,
            "https://www.remoterocketship.com/publicjobs/company/fundamental-tech/jobs/software-engineer-ml-spain-remote/"
        );
    }

    #[test]
    fn company_description_uses_camel_case_key() {
        let company: RawCompany =
            serde_json::from_str(r#"{"name":"X","slug":"x","chatGPTDescription":"desc"}"#)
                .expect("company parses");
        assert_eq!(company.chat_gpt_description.as_deref(), Some("desc"));
    }

    #[test]
    fn page_url_sets_page_and_preserves_params() {
        let url = "https://www.remoterocketship.com/jobs/software-engineer/?locations=Europe&keywords=rust,python,dotnet&showRemoteJobs=true&showHybridJobs=false&showOnsiteJobs=false";
        let next = page_url(url, 2).expect("valid url");
        assert!(next.contains("locations=Europe"));
        assert!(next.contains("sort=DateAdded"));
        assert!(next.contains("page=2"));
        assert!(
            page_url(
                "https://www.remoterocketship.com/remote-jobs/?locations=Europe",
                1
            )
            .is_err()
        );
    }
}
