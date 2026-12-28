use crate::browser::{BrowserExt, wait_for_with_challenge_recovery};
use crate::db::{Db, UpsertResult};
use crate::language::LanguageService;
use crate::models::{Data, HimalayasJobDetail, NewJob, Platform, classify_language};
use crate::platforms::{FetchState, PlatformClient};
use crate::term::CursorGuard;
use anyhow::{Result, anyhow, bail};
use async_trait::async_trait;
use chromiumoxide::Page;
use chromiumoxide::browser::Browser;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::time::Duration;
use tokio::time::sleep;

const FETCH_PAGE_JS: &str = include_str!("himalayas/fetch_page.js");
const FETCH_DETAIL_JS: &str = include_str!("himalayas/fetch_detail.js");
const CONFIG_PLACEHOLDER: &str = "__CONFIG__";
const START_URL: &str = "https://himalayas.app/jobs";
const MAX_JOB_AGE_DAYS: i64 = 31;
const CHALLENGE_JS: &str = "document.title.includes('Just a moment') || !!document.querySelector('#challenge-running') || document.title.includes('Attention Required')";
const READY_JS: &str =
    "document.title.includes('Himalayas') && !document.title.includes('Just a moment')";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RawHimalayasCard {
    pub path: String,
    pub url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub company: String,
    #[serde(default)]
    pub posted_at: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum OneOrMany<T> {
    One(T),
    Many(Vec<T>),
}

impl<T> OneOrMany<T> {
    fn into_vec(self) -> Vec<T> {
        match self {
            Self::One(value) => vec![value],
            Self::Many(values) => values,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum RawLogo {
    Url(String),
    Object { url: String },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawHiringOrganization {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    logo: Option<RawLogo>,
}

#[derive(Debug, Clone, Deserialize)]
struct RawLocationRequirement {
    #[serde(default)]
    name: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawExperienceRequirements {
    #[serde(default)]
    months_of_experience: Option<u32>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawSalaryRange {
    #[serde(default)]
    min_value: Option<f64>,
    #[serde(default)]
    max_value: Option<f64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum RawSalaryValue {
    Number(f64),
    Range(RawSalaryRange),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawBaseSalary {
    #[serde(default)]
    currency: Option<String>,
    #[serde(default)]
    value: Option<RawSalaryValue>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawHimalayasJob {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub date_posted: String,
    #[serde(default)]
    pub valid_through: Option<String>,
    #[serde(default)]
    employment_type: Option<OneOrMany<String>>,
    #[serde(default)]
    hiring_organization: Option<RawHiringOrganization>,
    #[serde(default)]
    applicant_location_requirements: Option<OneOrMany<RawLocationRequirement>>,
    #[serde(default)]
    experience_requirements: Option<RawExperienceRequirements>,
    #[serde(default)]
    base_salary: Option<RawBaseSalary>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct HimalayasPage {
    #[serde(default)]
    pub jobs: Vec<RawHimalayasCard>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct FetchedHimalayasDetail {
    #[serde(default)]
    job: Option<RawHimalayasJob>,
    #[serde(default)]
    error: Option<String>,
}

fn parse_datetime(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).map_or_else(|_| Utc::now(), |d| d.with_timezone(&Utc))
}

fn parse_optional_datetime(s: Option<&str>) -> Option<DateTime<Utc>> {
    s.filter(|s| !s.is_empty())
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|d| d.with_timezone(&Utc))
}

pub fn page_url(url: &str, page: u32) -> Result<String> {
    let mut parsed = url::Url::parse(url)?;
    let host = parsed.host_str().unwrap_or_default();
    if host != "himalayas.app" && !host.ends_with(".himalayas.app") {
        bail!("Himalayas URL must be on himalayas.app");
    }
    if !parsed.path().starts_with("/jobs") {
        bail!("Himalayas URL must use /jobs path");
    }
    let pairs: Vec<(String, String)> = parsed
        .query_pairs()
        .filter(|(k, _)| k != "page" && k != "sort")
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    parsed.set_query(None);
    {
        let mut query = parsed.query_pairs_mut();
        for (key, value) in &pairs {
            query.append_pair(key, value);
        }
        query.append_pair("sort", "recent");
        query.append_pair("page", &page.to_string());
    }
    Ok(parsed.into())
}

fn company_slug_from_path(path: &str) -> String {
    let segments: Vec<&str> = path.trim_matches('/').split('/').collect();
    match segments.as_slice() {
        ["companies", slug, "jobs", _] => (*slug).to_string(),
        _ => String::new(),
    }
}

fn employment_types(types: Option<OneOrMany<String>>) -> Vec<String> {
    types
        .map_or_else(Vec::new, OneOrMany::into_vec)
        .into_iter()
        .map(|value| match value.as_str() {
            "FULL_TIME" => "Full Time".to_string(),
            "PART_TIME" => "Part Time".to_string(),
            "CONTRACTOR" => "Contractor".to_string(),
            "TEMPORARY" => "Temporary".to_string(),
            "INTERN" => "Intern".to_string(),
            "VOLUNTEER" => "Volunteer".to_string(),
            _ => value,
        })
        .collect()
}

fn location_restrictions(requirements: Option<OneOrMany<RawLocationRequirement>>) -> Vec<String> {
    requirements
        .map_or_else(Vec::new, OneOrMany::into_vec)
        .into_iter()
        .filter_map(|item| item.name)
        .filter(|name| !name.trim().is_empty())
        .collect()
}

fn logo_url(logo: Option<&RawLogo>) -> Option<String> {
    let logo = logo?;
    let url = match logo {
        RawLogo::Url(url) | RawLogo::Object { url } => url,
    };
    Some(url.clone())
}

fn salary_text(salary: Option<&RawBaseSalary>) -> Option<String> {
    let salary = salary?;
    let currency = salary.currency.as_deref().unwrap_or("USD");
    match salary.value.as_ref()? {
        RawSalaryValue::Number(value) => Some(format!("{value:.0} {currency}")),
        RawSalaryValue::Range(range) => Some(format!(
            "{:.0} - {:.0} {currency}",
            range.min_value?, range.max_value?
        )),
    }
}

#[must_use]
pub fn raw_to_job(card: &RawHimalayasCard, raw: &RawHimalayasJob) -> NewJob {
    let posted_at = parse_datetime(&raw.date_posted);
    let company = raw
        .hiring_organization
        .as_ref()
        .and_then(|org| org.name.clone())
        .filter(|name| !name.trim().is_empty())
        .or_else(|| (!card.company.is_empty()).then(|| card.company.clone()))
        .unwrap_or_default();
    let company_logo = raw
        .hiring_organization
        .as_ref()
        .and_then(|org| logo_url(org.logo.as_ref()));
    let employment_type = employment_types(raw.employment_type.clone());
    let location_restrictions = location_restrictions(raw.applicant_location_requirements.clone());
    let experience_months = raw
        .experience_requirements
        .as_ref()
        .and_then(|req| req.months_of_experience);
    let budget = salary_text(raw.base_salary.as_ref());
    let description = raw.description.trim().to_string();
    let title = if raw.title.trim().is_empty() {
        card.title.clone()
    } else {
        raw.title.clone()
    };

    NewJob {
        platform: Platform::Himalayas,
        external_id: card.path.trim_start_matches('/').to_string(),
        title,
        url: card.url.clone(),
        budget: budget.clone(),
        tags: card.tags.clone(),
        raw: Data::Himalayas {
            detail: HimalayasJobDetail {
                company: company.clone(),
                company_slug: company_slug_from_path(&card.path),
                company_logo,
                location_restrictions,
                employment_type,
                experience_months,
                salary: budget,
                categories: card.tags.clone(),
                description,
                posted_at,
                expiry_date: parse_optional_datetime(raw.valid_through.as_deref()),
            },
        },
        company: (!company.is_empty()).then_some(company),
        created_at: posted_at,
        remote: true,
    }
}

pub struct HimalayasScraper {
    lang: LanguageService,
}

impl HimalayasScraper {
    #[must_use]
    pub fn new(lang: LanguageService) -> Self {
        Self { lang }
    }

    async fn open_page(browser: &Browser) -> Result<Page> {
        let page = browser.new_blank_tab().await?;
        page.goto(START_URL).await?;
        let ready = wait_for_with_challenge_recovery(
            &page,
            READY_JS,
            Some(CHALLENGE_JS),
            Some(60),
            Some(Duration::from_millis(500)),
            None,
        )
        .await?;
        if !ready {
            bail!("Himalayas page did not load: {START_URL}");
        }
        Ok(page)
    }

    async fn fetch_page(&self, page: &Page, url: &str) -> Result<HimalayasPage> {
        let config = serde_json::json!({ "url": url });
        let js = FETCH_PAGE_JS.replace(CONFIG_PLACEHOLDER, &config.to_string());
        let result: HimalayasPage = page.evaluate(js.as_str()).await?.into_value()?;
        if let Some(error) = result.error {
            bail!("himalayas list fetch failed: {error}");
        }
        Ok(result)
    }

    async fn fetch_detail(&self, page: &Page, url: &str) -> Result<RawHimalayasJob> {
        let config = serde_json::json!({ "url": url });
        let js = FETCH_DETAIL_JS.replace(CONFIG_PLACEHOLDER, &config.to_string());
        let result: FetchedHimalayasDetail = page.evaluate(js.as_str()).await?.into_value()?;
        if let Some(error) = result.error {
            bail!("himalayas detail fetch failed: {error}");
        }
        result
            .job
            .ok_or_else(|| anyhow!("himalayas detail missing JobPosting JSON-LD: {url}"))
    }
}

#[async_trait]
impl PlatformClient for HimalayasScraper {
    fn name(&self) -> &'static str {
        "himalayas"
    }

    async fn fetch_with_browser(
        &self,
        browser: &Browser,
        db: &Db,
        url: &str,
        pause_ms: u64,
    ) -> Result<FetchState> {
        let page = Self::open_page(browser).await?;
        let mut state = FetchState::new();
        let _guard = CursorGuard::new();
        let cutoff = Utc::now() - chrono::Duration::days(MAX_JOB_AGE_DAYS);
        let mut page_num = 1u32;
        let mut seen_paths: HashSet<String> = HashSet::new();

        loop {
            let listing = self.fetch_page(&page, &page_url(url, page_num)?).await?;
            if listing.jobs.is_empty() {
                break;
            }
            if listing.jobs.iter().all(|card| {
                card.posted_at
                    .as_deref()
                    .is_some_and(|posted| parse_datetime(posted) < cutoff)
            }) {
                break;
            }
            if listing
                .jobs
                .first()
                .is_some_and(|first| seen_paths.contains(&first.path))
            {
                break;
            }

            for card in &listing.jobs {
                if card.path.is_empty() || card.title.is_empty() {
                    state.inc_skipped();
                    continue;
                }
                if !seen_paths.insert(card.path.clone()) {
                    continue;
                }
                let posted_at = card
                    .posted_at
                    .as_deref()
                    .map_or_else(Utc::now, parse_datetime);
                if posted_at < cutoff {
                    state.inc_skipped();
                } else {
                    let external_id = card.path.trim_start_matches('/').to_string();
                    if db
                        .job_updated_at(&Platform::Himalayas, &external_id)
                        .await?
                        .is_some()
                    {
                        state.inc_existing();
                    } else if db.is_rejected(&Platform::Himalayas, &external_id).await? {
                        state.inc_skipped();
                    } else {
                        sleep(Duration::from_millis(pause_ms)).await;
                        match self.fetch_detail(&page, &card.url).await {
                            Ok(detail) => {
                                let job = raw_to_job(card, &detail);
                                if classify_language(&self.lang, &job).await? {
                                    match db.upsert_job(&job).await? {
                                        UpsertResult::New(_) => state.inc_new(),
                                        UpsertResult::Updated(_) => state.inc_existing(),
                                        UpsertResult::Duplicate(_) => {
                                            state.inc_existing();
                                            db.mark_rejected(
                                                &Platform::Himalayas,
                                                &external_id,
                                                "duplicate",
                                            )
                                            .await?;
                                        }
                                    }
                                } else {
                                    state.inc_skipped();
                                    db.mark_rejected(
                                        &Platform::Himalayas,
                                        &external_id,
                                        "non_english",
                                    )
                                    .await?;
                                }
                            }
                            Err(error) => {
                                eprintln!(
                                    "\n    Warning: failed to fetch detail for {external_id}: {error}"
                                );
                                state.inc_skipped();
                            }
                        }
                    }
                }
                eprint!("{}", state.progress_line(None, &card.title));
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

    const CARD_JSON: &str = r#"{
        "path": "/companies/accenture/jobs/agentic-identity-security-consultant",
        "url": "https://himalayas.app/companies/accenture/jobs/agentic-identity-security-consultant",
        "title": "Agentic Identity Security Consultant",
        "company": "Accenture",
        "posted_at": "2026-12-20T10:00:00.000Z",
        "tags": ["Security", "Consultant"]
    }"#;

    const DETAIL_JSON: &str = r#"{
        "@context": "https://schema.org",
        "@type": "JobPosting",
        "title": "Agentic Identity Security Consultant",
        "description": "Build secure agentic identity systems.",
        "datePosted": "2026-12-20T10:00:00.000Z",
        "validThrough": "2027-01-20T10:00:00.000Z",
        "employmentType": "FULL_TIME",
        "hiringOrganization": {
            "@type": "Organization",
            "name": "Accenture",
            "url": "https://himalayas.app/companies/accenture",
            "logo": {
                "@type": "ImageObject",
                "url": "https://cdn-images.himalayas.app/logo"
            }
        },
        "applicantLocationRequirements": [
            {"@type": "Country", "name": "United States"}
        ],
        "experienceRequirements": {
            "@type": "OccupationalExperienceRequirements",
            "monthsOfExperience": 36
        },
        "baseSalary": {
            "@type": "MonetaryAmount",
            "currency": "USD",
            "value": {
                "@type": "QuantitativeValue",
                "minValue": 54400,
                "maxValue": 205800,
                "unitText": "YEAR"
            }
        }
    }"#;

    #[test]
    fn response_parses_and_maps_fields() {
        let card: RawHimalayasCard = serde_json::from_str(CARD_JSON).expect("card fixture parses");
        let raw: RawHimalayasJob =
            serde_json::from_str(DETAIL_JSON).expect("detail fixture parses");
        let job = raw_to_job(&card, &raw);

        assert_eq!(job.platform, Platform::Himalayas);
        assert_eq!(
            job.external_id,
            "companies/accenture/jobs/agentic-identity-security-consultant"
        );
        assert_eq!(job.title, "Agentic Identity Security Consultant");
        assert_eq!(
            job.url,
            "https://himalayas.app/companies/accenture/jobs/agentic-identity-security-consultant"
        );
        assert_eq!(job.tags, vec!["Security", "Consultant"]);
        assert_eq!(job.company.as_deref(), Some("Accenture"));
        assert_eq!(job.created_at.to_rfc3339(), "2026-12-20T10:00:00+00:00");
        assert_eq!(job.budget.as_deref(), Some("54400 - 205800 USD"));
        assert!(job.remote);

        let Data::Himalayas { detail } = &job.raw else {
            panic!("expected himalayas detail");
        };
        assert_eq!(detail.company, "Accenture");
        assert_eq!(detail.company_slug, "accenture");
        assert_eq!(
            detail.company_logo.as_deref(),
            Some("https://cdn-images.himalayas.app/logo")
        );
        assert_eq!(detail.location_restrictions, vec!["United States"]);
        assert_eq!(detail.employment_type, vec!["Full Time"]);
        assert_eq!(detail.experience_months, Some(36));
        assert_eq!(detail.salary.as_deref(), Some("54400 - 205800 USD"));
        assert_eq!(detail.categories, vec!["Security", "Consultant"]);
        assert_eq!(detail.description, "Build secure agentic identity systems.");
        assert_eq!(
            detail.expiry_date.expect("expiry date").to_rfc3339(),
            "2027-01-20T10:00:00+00:00"
        );
        assert_eq!(job.raw.company().as_deref(), Some("Accenture"));
        assert!(job.advert_text().contains("agentic identity"));
    }

    #[test]
    fn page_url_forces_recent_sort_and_preserves_filters() {
        let url = "https://himalayas.app/jobs/rust?salary=100000&currency=USD&salary-required=true&sort=relevant&page=4";
        let next = page_url(url, 2).expect("page url builds");
        assert!(next.contains("salary=100000"));
        assert!(next.contains("currency=USD"));
        assert!(next.contains("salary-required=true"));
        assert!(next.contains("sort=recent"));
        assert!(next.contains("page=2"));
        assert!(!next.contains("sort=relevant"));
        assert!(!next.contains("page=4"));
    }

    #[test]
    fn page_url_rejects_foreign_host() {
        assert!(page_url("https://example.com/jobs/rust", 1).is_err());
    }
}
