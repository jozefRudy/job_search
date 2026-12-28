use crate::language::LanguageService;
use anyhow::Result;
use chrono::{DateTime, Utc};
use clap::ValueEnum;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fmt;
use std::sync::LazyLock;
use utoipa::IntoParams;
use utoipa::ToSchema;

/// Platform-specific scraped data stored on each job.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(tag = "platform", rename_all = "lowercase")]
pub enum Data {
    Upwork { detail: UpworkJobDetail },
    Nofluffjobs { detail: NoFluffJobDetail },
    Efinancialcareers { detail: EfinancialcareersJobDetail },
    Hackernews { detail: HackerNewsJobDetail },
    LinkedIn { detail: LinkedInJobDetail },
    Workatastartup { detail: WorkAtStartupJobDetail },
    Reddit { detail: RedditJobDetail },
    Wellfound { detail: WellfoundJobDetail },
    Remoterocketship { detail: RemoterocketshipJobDetail },
    Justjoin { detail: JustjoinJobDetail },
    Jobicy { detail: JobicyJobDetail },
    Remoteok { detail: RemoteokJobDetail },
    Himalayas { detail: HimalayasJobDetail },
    Greenhouse { detail: AtsJobDetail },
    Ashby { detail: AtsJobDetail },
    Lever { detail: AtsJobDetail },
    Other { detail: OtherJobDetail },
}

impl Data {
    /// Company name from the platform detail (Upwork has none — client name
    /// is not scraped). Computed from `raw` JSON; no DB column needed.
    #[must_use]
    pub fn company(&self) -> Option<String> {
        match self {
            Data::Nofluffjobs { detail } => Some(detail.company.clone()),
            Data::Efinancialcareers { detail } => Some(detail.company.clone()),
            Data::Hackernews { detail } => detail.company.clone(),
            Data::LinkedIn { detail } => Some(detail.company.clone()),
            Data::Workatastartup { detail } => Some(detail.company_name.clone()),
            Data::Reddit { detail } => detail.company.clone(),
            Data::Wellfound { detail } => Some(detail.company_name.clone()),
            Data::Remoterocketship { detail } => Some(detail.company.clone()),
            Data::Justjoin { detail } => Some(detail.company.clone()),
            Data::Jobicy { detail } => Some(detail.company.clone()),
            Data::Remoteok { detail } => Some(detail.company.clone()),
            Data::Himalayas { detail } => Some(detail.company.clone()),
            Data::Greenhouse { detail } | Data::Ashby { detail } | Data::Lever { detail } => {
                Some(detail.company.clone())
            }
            Data::Upwork { .. } => None,
            Data::Other { detail } => detail.company.clone(),
        }
    }
}

/// Provider-agnostic detail for manually added jobs.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
pub struct OtherJobDetail {
    pub company: Option<String>,
    pub description: String,
}

/// Normalized detail shared by all ATS boards (greenhouse/ashby/lever).
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
pub struct AtsJobDetail {
    pub company: String,
    pub description: String,
    pub location_names: Vec<String>,
}

/// Full detail of a Wellfound job from the SSR Apollo cache
/// (`JobListingSearchResult` + resolved `StartupResult`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
pub struct WellfoundJobDetail {
    pub description: String,
    pub compensation: Option<String>,
    pub job_type: String,
    pub location_names: Vec<String>,
    pub remote: bool,
    pub remote_kind: Option<String>,
    pub accepted_remote_location_names: Vec<String>,
    pub years_experience_min: Option<u32>,
    pub years_experience_max: Option<u32>,
    pub primary_role_title: Option<String>,
    pub company_name: String,
    pub company_slug: Option<String>,
    pub company_size: Option<String>,
    pub company_high_concept: Option<String>,
    pub company_logo_url: Option<String>,
    pub posted_at: DateTime<Utc>,
}

impl WellfoundJobDetail {
    // Default derive leaves posted_at as epoch; keep consistent with other
    // platforms that default posted_at to now.
}

/// Full detail scraped from a RemoteRocketship public job page.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
pub struct RemoterocketshipJobDetail {
    pub company: String,
    pub company_slug: String,
    pub company_description: String,
    pub location: String,
    pub location_countries: Vec<String>,
    pub location_type: String,
    pub employment_type: String,
    pub salary: Option<String>,
    pub tech_stack: Vec<String>,
    pub public_url: String,
    pub description: String,
    pub requirements: String,
    pub benefits: String,
    pub posted_at: DateTime<Utc>,
}

/// Full detail scraped from a JustJoin.it job via the public JSON API.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
pub struct JustjoinJobDetail {
    pub company: String,
    pub city: String,
    pub locations: Vec<String>,
    pub workplace_type: String,
    pub experience_level: String,
    pub salary: Option<String>,
    pub required_skills: Vec<JustjoinSkill>,
    pub nice_to_have_skills: Vec<JustjoinSkill>,
    pub languages: Vec<String>,
    pub apply_method: Option<String>,
    pub apply_url: Option<String>,
    pub description: String,
    pub posted_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
pub struct JustjoinSkill {
    pub name: String,
    pub level: Option<i64>,
}

/// Full detail from a Jobicy public JSON API job.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
pub struct JobicyJobDetail {
    pub company: String,
    pub company_slug: String,
    pub company_logo: Option<String>,
    pub industry: Vec<String>,
    pub job_type: Vec<String>,
    pub level: String,
    pub geo: String,
    pub excerpt: String,
    pub description: String,
    pub posted_at: DateTime<Utc>,
    pub expiry_date: Option<DateTime<Utc>>,
}

/// Full detail from a Remote OK public API job.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
pub struct RemoteokJobDetail {
    pub company: String,
    pub company_logo: Option<String>,
    pub location: String,
    pub tags: Vec<String>,
    pub slug: String,
    pub description: String,
    pub salary: Option<String>,
    pub apply_url: String,
    pub posted_at: DateTime<Utc>,
}

/// Full detail from a Himalayas public job page JSON-LD.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
pub struct HimalayasJobDetail {
    pub company: String,
    pub company_slug: String,
    pub company_logo: Option<String>,
    pub location_restrictions: Vec<String>,
    pub employment_type: Vec<String>,
    pub experience_months: Option<u32>,
    pub salary: Option<String>,
    pub categories: Vec<String>,
    pub description: String,
    pub posted_at: DateTime<Utc>,
    pub expiry_date: Option<DateTime<Utc>>,
}

/// Full detail of a Work at a Startup (Y Combinator) job from the Algolia
/// `WaaSPublicCompanyJob` index.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
pub struct WorkAtStartupJobDetail {
    pub description: String,
    pub job_type: String,
    pub remote: String,
    pub role: String,
    pub eng_type: Vec<String>,
    pub min_experience: Option<u32>,
    pub skills: Vec<String>,
    pub has_salary: bool,
    pub has_equity: bool,
    pub has_interview_process: bool,
    pub us_visa_required: String,
    pub company_name: String,
    pub company_website: Option<String>,
    pub company_description: Option<String>,
    pub company_parent_sector: Option<String>,
    pub company_team_size: Option<u32>,
    pub company_waas_stage: Option<String>,
}

/// Full detail from an individual Reddit post or megathread comment.
/// `is_job_ad` is an extraction-layer gate only and intentionally absent here.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RedditJobDetail {
    pub subreddit: String,
    pub author: String,
    pub permalink: String,
    pub company: Option<String>,
    pub role: Option<String>,
    pub location: Option<String>,
    pub description: String,
    pub posted_at: DateTime<Utc>,
}

impl Default for RedditJobDetail {
    fn default() -> Self {
        Self {
            subreddit: String::new(),
            author: String::new(),
            permalink: String::new(),
            company: None,
            role: None,
            location: None,
            description: String::new(),
            posted_at: Utc::now(),
        }
    }
}

/// Full detail scraped from an individual Hacker News "Who is hiring?" comment.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
pub struct HackerNewsJobDetail {
    pub author: String,
    pub author_threads_url: String,
    pub company: Option<String>,
    pub role: Option<String>,
    pub location: Option<String>,
    pub description: String,
}

/// Full detail scraped from an individual eFinancialCareers job page.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct EfinancialcareersJobDetail {
    pub company: String,
    pub location: String,
    pub employment_type: String,
    pub work_arrangement_type: String,
    pub salary: String,
    pub description: String,
    pub posted_at: DateTime<Utc>,
}

impl Default for EfinancialcareersJobDetail {
    fn default() -> Self {
        Self {
            company: String::new(),
            location: String::new(),
            employment_type: String::new(),
            work_arrangement_type: String::new(),
            salary: String::new(),
            description: String::new(),
            posted_at: Utc::now(),
        }
    }
}

/// Full detail scraped from a LinkedIn job posting via Voyager API.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct LinkedInJobDetail {
    pub company: String,
    pub location: String,
    pub workplace_type: String,
    pub employment_type: String,
    pub job_function: String,
    pub industries: String,
    pub description: String,
    pub salary: String,
    pub posted_at: DateTime<Utc>,
}

impl Default for LinkedInJobDetail {
    fn default() -> Self {
        Self {
            company: String::new(),
            location: String::new(),
            workplace_type: String::new(),
            employment_type: String::new(),
            job_function: String::new(),
            industries: String::new(),
            description: String::new(),
            salary: String::new(),
            posted_at: Utc::now(),
        }
    }
}

/// Full detail scraped from an individual Upwork job page.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct UpworkJobDetail {
    pub proposals: String,
    pub last_viewed: Option<DateTime<Utc>>,
    pub interviewing: String,
    pub invites_sent: String,
    pub unanswered_invites: String,
    pub description: String,
    pub exact_budget: String,
    pub experience_level: String,
    pub hires: String,
    pub project_type: String,
    pub duration: String,
    pub hours_per_week: String,
    pub tags: Vec<String>,
    pub posted_at: DateTime<Utc>,
}

impl Default for UpworkJobDetail {
    fn default() -> Self {
        Self {
            proposals: String::new(),
            last_viewed: None,
            interviewing: String::new(),
            invites_sent: String::new(),
            unanswered_invites: String::new(),
            description: String::new(),
            exact_budget: String::new(),
            experience_level: String::new(),
            hires: String::new(),
            project_type: String::new(),
            duration: String::new(),
            hours_per_week: String::new(),
            tags: Vec::new(),
            posted_at: Utc::now(),
        }
    }
}

static RELATIVE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(yesterday|last\s+(?:week|month|quarter))|(\d+)\s*([a-z]+)(?:\s+ago)?")
        .unwrap()
});

pub fn parse_relative_time(text: &str) -> Option<DateTime<Utc>> {
    let now = Utc::now();
    let caps = RELATIVE_RE.captures(text)?;

    if let Some(special) = caps.get(1) {
        match special.as_str().to_lowercase().as_str() {
            "yesterday" => return Some(now - chrono::Duration::days(1)),
            "last week" => return Some(now - chrono::Duration::days(7)),
            "last month" => return Some(now - chrono::Duration::days(30)),
            "last quarter" => return Some(now - chrono::Duration::days(90)),
            _ => {}
        }
    }

    let n: i64 = caps.get(2)?.as_str().parse().ok()?;
    let unit = caps.get(3)?.as_str().to_lowercase();
    unit_to_duration(&unit, n, now)
}

fn unit_to_duration(unit: &str, n: i64, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    match unit {
        "m" | "min" | "mins" | "minute" | "minutes" => Some(now - chrono::Duration::minutes(n)),
        "h" | "hr" | "hrs" | "hour" | "hours" => Some(now - chrono::Duration::hours(n)),
        "d" | "day" | "days" => Some(now - chrono::Duration::days(n)),
        "w" | "week" | "weeks" => Some(now - chrono::Duration::days(n * 7)),
        "mo" | "month" | "months" => Some(now - chrono::Duration::days(n * 30)),
        "quarter" | "quarters" => Some(now - chrono::Duration::days(n * 90)),
        _ => None,
    }
}

/// Full detail scraped from an individual `NoFluffJobs` job page.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct NoFluffJobDetail {
    pub company: String,
    pub seniority: String,
    pub locations: Vec<String>,
    pub must_have: Vec<String>,
    pub description: String,
    pub requirements: String,
    pub nice_to_have: String,
    pub offer_valid_until: String,
    pub languages: Vec<String>,
    pub posted_at: DateTime<Utc>,
    pub employment_type: Option<String>,
}

impl Default for NoFluffJobDetail {
    fn default() -> Self {
        Self {
            company: String::new(),
            seniority: String::new(),
            locations: Vec::new(),
            must_have: Vec::new(),
            description: String::new(),
            requirements: String::new(),
            nice_to_have: String::new(),
            offer_valid_until: String::new(),
            languages: Vec::new(),
            posted_at: Utc::now(),
            employment_type: None,
        }
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type, ValueEnum, ToSchema,
)]
#[clap(rename_all = "lower")]
#[sqlx(rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Efinancialcareers,
    Hackernews,
    NoFluffJobs,
    Upwork,
    LinkedIn,
    Workatastartup,
    Reddit,
    Wellfound,
    Remoterocketship,
    Justjoin,
    Jobicy,
    Remoteok,
    Himalayas,
    Greenhouse,
    Ashby,
    Lever,
    Other,
}

impl fmt::Display for Platform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Platform::Efinancialcareers => write!(f, "efinancialcareers"),
            Platform::Hackernews => write!(f, "hackernews"),
            Platform::NoFluffJobs => write!(f, "nofluffjobs"),
            Platform::Upwork => write!(f, "upwork"),
            Platform::LinkedIn => write!(f, "linkedin"),
            Platform::Workatastartup => write!(f, "workatastartup"),
            Platform::Reddit => write!(f, "reddit"),
            Platform::Wellfound => write!(f, "wellfound"),
            Platform::Remoterocketship => write!(f, "remoterocketship"),
            Platform::Justjoin => write!(f, "justjoin"),
            Platform::Jobicy => write!(f, "jobicy"),
            Platform::Remoteok => write!(f, "remoteok"),
            Platform::Himalayas => write!(f, "himalayas"),
            Platform::Greenhouse => write!(f, "greenhouse"),
            Platform::Ashby => write!(f, "ashby"),
            Platform::Lever => write!(f, "lever"),
            Platform::Other => write!(f, "other"),
        }
    }
}

impl From<String> for Platform {
    fn from(s: String) -> Self {
        match s.as_str() {
            "efinancialcareers" => Platform::Efinancialcareers,
            "hackernews" => Platform::Hackernews,
            "nofluffjobs" => Platform::NoFluffJobs,
            "upwork" => Platform::Upwork,
            "linkedin" => Platform::LinkedIn,
            "workatastartup" => Platform::Workatastartup,
            "reddit" => Platform::Reddit,
            "wellfound" => Platform::Wellfound,
            "remoterocketship" => Platform::Remoterocketship,
            "justjoin" => Platform::Justjoin,
            "jobicy" => Platform::Jobicy,
            "remoteok" => Platform::Remoteok,
            "himalayas" => Platform::Himalayas,
            "greenhouse" => Platform::Greenhouse,
            "ashby" => Platform::Ashby,
            "lever" => Platform::Lever,
            "other" => Platform::Other,
            _ => panic!("unknown platform in db: '{s}'"),
        }
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ValueEnum, ToSchema, sqlx::Type,
)]
#[sqlx(rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum Rating {
    Liked,
    Disliked,
    Neutral,
}

impl From<String> for Rating {
    fn from(s: String) -> Self {
        match s.as_str() {
            "liked" => Rating::Liked,
            "disliked" => Rating::Disliked,
            "neutral" => Rating::Neutral,
            _ => panic!("unknown rating in db: '{s}'"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Paginated<T> {
    pub items: Vec<T>,
    pub total: i64,
}

/**
 * Sorts available in the API and CLI.
 *
 * `Relevance` is used only by the vector search path and is not DB-sortable.
 */
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    #[default]
    Created,
    UpworkViewed,
    Applied,
    Relevance,
}

impl Sort {
    #[must_use]
    pub fn order_by_sql(&self) -> &'static str {
        match self {
            Sort::Created => "j.created_at DESC",
            Sort::UpworkViewed => "j.upwork_last_viewed_at DESC NULLS LAST",
            Sort::Applied => "r.applied_at DESC NULLS LAST",
            // `Relevance` is handled by the vector search path, not SQL.
            Sort::Relevance => unreachable!("Relevance sort is not SQL-sortable"),
        }
    }
}

fn default_page() -> usize {
    1
}
fn default_page_size() -> usize {
    20
}

#[derive(Debug, Deserialize, ToSchema, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListQuery {
    pub platform: Option<Platform>,
    pub rating: Option<Rating>,
    pub applied: Option<bool>,
    pub remote: Option<bool>,
    /// Only jobs created within the last N days.
    pub recency: Option<u32>,
    pub search: Option<String>,
    #[serde(default)]
    pub sort_by: Sort,
    #[serde(default = "default_page")]
    pub page: usize,
    #[serde(default = "default_page_size")]
    pub page_size: usize,
}

/// Job as produced by platform fetchers, before persistence.
/// Has no `rating`/`note`/`applied_at` — user state lives in the DB and is
/// never overwritten by re-fetching.
#[derive(Debug, Clone)]
pub struct NewJob {
    pub platform: Platform,
    pub external_id: String,
    pub title: String,
    pub url: String,
    pub budget: Option<String>,
    pub tags: Vec<String>,
    pub raw: Data,
    pub company: Option<String>,
    pub created_at: DateTime<Utc>,
    pub remote: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Job {
    pub id: i64,
    pub platform: Platform,
    pub external_id: String,
    pub title: String,
    pub url: String,
    pub budget: Option<String>,
    pub tags: Vec<String>,
    pub raw: Data,
    pub company: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub note: Option<String>,
    pub rating: Rating,
    pub applied_at: Option<DateTime<Utc>>,
    pub remote: bool,
}

/// Single text blob from all available advert text for language detection and embedding.
#[must_use]
pub fn advert_text(title: &str, raw: &Data) -> String {
    let mut text = String::new();
    let mut seen = HashSet::new();
    let mut append = |s: &str| {
        if !s.is_empty() && !seen.contains(s) {
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(s);
            seen.insert(s.to_string());
        }
    };
    append(title);
    match raw {
        Data::Upwork { detail } => {
            append(&detail.description);
        }
        Data::Nofluffjobs { detail } => {
            append(&detail.description);
            append(&detail.requirements);
            append(&detail.must_have.join(", "));
            append(&detail.nice_to_have);
        }
        Data::Efinancialcareers { detail } => {
            append(&detail.description);
        }
        Data::Hackernews { detail } => {
            append(&detail.description);
        }
        Data::LinkedIn { detail } => {
            append(&detail.description);
        }
        Data::Workatastartup { detail } => {
            append(&detail.description);
            append(&detail.skills.join(", "));
        }
        Data::Reddit { detail } => {
            append(&detail.description);
        }
        Data::Wellfound { detail } => {
            append(&detail.description);
        }
        Data::Justjoin { detail } => {
            append(&detail.description);
            let skills = detail
                .required_skills
                .iter()
                .chain(detail.nice_to_have_skills.iter())
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            append(&skills);
        }
        Data::Remoterocketship { detail } => {
            append(&detail.description);
            append(&detail.requirements);
        }
        Data::Jobicy { detail } => {
            append(&detail.description);
            append(&detail.industry.join(", "));
        }
        Data::Remoteok { detail } => {
            append(&detail.description);
            append(&detail.tags.join(", "));
        }
        Data::Himalayas { detail } => {
            append(&detail.description);
            append(&detail.categories.join(", "));
        }
        Data::Greenhouse { detail } | Data::Ashby { detail } | Data::Lever { detail } => {
            append(&detail.description);
        }
        Data::Other { detail } => {
            append(&detail.description);
        }
    }
    text
}

impl NewJob {
    #[must_use]
    pub fn advert_text(&self) -> String {
        advert_text(&self.title, &self.raw)
    }

    /// Returns true if the job has textual detail beyond the title, making it
    /// suitable for content-hash deduplication.
    #[must_use]
    pub fn has_description(&self) -> bool {
        let advert_text = self.advert_text();
        let advert_text = advert_text.trim();
        let title = self.title.trim();
        !advert_text.is_empty() && advert_text != title
    }
}

impl Job {
    #[must_use]
    pub fn advert_text(&self) -> String {
        advert_text(&self.title, &self.raw)
    }
}

/// Detect whether a job advert is English.
pub async fn classify_language(svc: &LanguageService, job: &NewJob) -> Result<bool> {
    svc.detect(&job.advert_text()).await
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct JobListResponse {
    pub jobs: Vec<Job>,
    pub total: usize,
    pub capped: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct RateRequest {
    pub rating: Rating,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ApplyRequest {
    pub applied: bool,
}

/// Filter criteria for job lists.
#[derive(Debug, Clone, Default)]
pub struct JobFilter {
    pub platform: Option<Platform>,
    pub applied: Option<bool>,
    pub rating: Option<Rating>,
    pub remote: Option<bool>,
    /// Only jobs created within the last N days.
    pub recency: Option<u32>,
}

/// Parsed budget value with consistent formatting.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Budget {
    Range {
        min: u32,
        max: u32,
        currency: String,
        period: Option<String>,
    },
    Single {
        amount: u32,
        currency: String,
        period: Option<String>,
    },
}

impl fmt::Display for Budget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Budget::Range {
                min,
                max,
                currency,
                period,
            } => {
                write!(f, "{min} - {max} {currency}")?;
                if let Some(p) = period {
                    write!(f, "/{p}")?;
                }
            }
            Budget::Single {
                amount,
                currency,
                period,
            } => {
                write!(f, "{amount} {currency}")?;
                if let Some(p) = period {
                    write!(f, "/{p}")?;
                }
            }
        }
        Ok(())
    }
}

impl Budget {
    /// Parse budget strings like "7 069 – 9 426 EUR" or "$50-$100/hr".
    /// `default_period` is applied when the string does not already specify one.
    #[must_use]
    pub fn parse(s: &str, default_period: Option<&str>) -> Option<Self> {
        let s = Self::normalize(s);
        Self::parse_code_prefix_range(&s, default_period)
            .or_else(|| Self::parse_symbol_prefix(&s, default_period))
            .or_else(|| Self::parse_suffix_currency(&s, default_period))
    }

    fn resolve_period(explicit: Option<String>, default: Option<&str>) -> Option<String> {
        explicit.or_else(|| default.map(std::string::ToString::to_string))
    }

    /// Parse currency-code-prefixed ranges like "USD120000 - USD140000 per annum".
    fn parse_code_prefix_range(s: &str, default_period: Option<&str>) -> Option<Budget> {
        static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(
                r"(?i)\b(USD|EUR|GBP|PLN|CHF)\s*(\d[\d,]*[kKmM]?)\s*-\s*(?:USD|EUR|GBP|PLN|CHF)\s*(\d[\d,]*[kKmM]?)\b",
            )
            .unwrap()
        });

        let (base, period) = Self::split_period(s);
        let caps = RE.captures(base.trim())?;
        let min = Self::parse_number(&caps[2])?;
        let max = Self::parse_number(&caps[3])?;
        Some(if min == max {
            Budget::Single {
                amount: min,
                currency: caps[1].to_ascii_uppercase(),
                period: Self::resolve_period(period, default_period),
            }
        } else {
            Budget::Range {
                min,
                max,
                currency: caps[1].to_ascii_uppercase(),
                period: Self::resolve_period(period, default_period),
            }
        })
    }

    fn normalize(s: &str) -> String {
        s.replace(['\u{00a0}', '\u{2007}', '\u{202f}'], " ")
    }

    fn split_period(s: &str) -> (&str, Option<String>) {
        let (base, period) = s.rsplit_once('/').unwrap_or((s, ""));
        let period = period.trim();
        if period.is_empty() {
            (base.trim(), None)
        } else {
            (base.trim(), Some(period.to_string()))
        }
    }

    fn parse_number(s: &str) -> Option<u32> {
        static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(r"(\d[\d\s,]*)(?:\.(\d+))?\s*([kKmM])?\b").unwrap()
        });

        let s = Self::normalize(s);
        let caps = RE.captures(s.trim())?;

        let integer: u32 = caps[1]
            .chars()
            .filter(char::is_ascii_digit)
            .collect::<String>()
            .parse()
            .ok()?;

        let fraction_part = caps.get(2).map(|m| m.as_str());
        let fraction_digits = fraction_part.map_or(0, str::len);
        let fraction: u32 = fraction_part.map_or(0, |s| {
            s.chars()
                .filter(char::is_ascii_digit)
                .collect::<String>()
                .parse()
                .unwrap_or(0)
        });

        let fraction_digits_u32 = u32::try_from(fraction_digits).unwrap_or(u32::MAX);

        let multiplier: u64 = match caps
            .get(3)
            .map(|m| m.as_str().to_ascii_lowercase())
            .as_deref()
        {
            Some("k") => 1_000,
            Some("m") => 1_000_000,
            _ => 1,
        };

        if fraction_digits == 0 {
            (u64::from(integer) * multiplier).try_into().ok()
        } else {
            let scale = 10_u64.pow(fraction_digits_u32);
            let value = (u64::from(integer) * scale + u64::from(fraction)) * multiplier / scale;
            value.try_into().ok()
        }
    }

    fn parse_range(s: &str) -> Option<(u32, u32)> {
        static RANGE_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(
                r"(?:\$|€|£|\b(?:USD|EUR|GBP|PLN|CHF)\b\s*)?(\d[\d\s,.$£€]*[kKmM]?)\s*(?:–|-|\s+to\s+)\s*(?:\$|€|£|\b(?:USD|EUR|GBP|PLN|CHF)\b\s*)?(\d[\d\s,.$£€]*[kKmM]?)\b",
            )
            .unwrap()
        });

        static CURRENCY_CODE_RANGE_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(
            || {
                regex::Regex::new(
                    r"(?i)(USD|EUR|GBP|PLN|CHF)\s*(\d[\d,]*[kKmM]?)\s*-\s*(USD|EUR|GBP|PLN|CHF)\s*(\d[\d,]*[kKmM]?)",
                )
                .unwrap()
            },
        );

        if let Some(caps) = CURRENCY_CODE_RANGE_RE.captures(s) {
            let min = Self::parse_number(&caps[2])?;
            let max = Self::parse_number(&caps[4])?;
            return Some((min, max));
        }

        if let Some(caps) = RANGE_RE.captures(s) {
            let min = Self::parse_number(&caps[1])?;
            let max = Self::parse_number(&caps[2])?;
            return Some((min, max));
        }

        let val = Self::parse_number(s)?;
        Some((val, val))
    }

    fn parse_symbol_prefix(s: &str, default_period: Option<&str>) -> Option<Budget> {
        let (base, period) = Self::split_period(s);

        let (currency, _) = if let Some(rest) = base.strip_prefix('$') {
            ("USD", rest)
        } else {
            let rest = base.strip_prefix('€')?;
            ("EUR", rest)
        };

        let (min, max) = Self::parse_range(base)?;
        Some(if min == max {
            Budget::Single {
                amount: min,
                currency: currency.to_string(),
                period: Self::resolve_period(period, default_period),
            }
        } else {
            Budget::Range {
                min,
                max,
                currency: currency.to_string(),
                period: Self::resolve_period(period, default_period),
            }
        })
    }

    fn parse_suffix_currency(s: &str, default_period: Option<&str>) -> Option<Budget> {
        let (base, period) = Self::split_period(s);

        for currency in ["EUR", "PLN", "USD", "GBP", "CHF"] {
            if base.contains(currency) {
                let prefix = base
                    .trim()
                    .strip_suffix(currency)
                    .or_else(|| base.trim().strip_prefix(currency))
                    .unwrap_or(base.trim());
                let (min, max) = Self::parse_range(prefix.trim())?;
                return Some(if min == max {
                    Budget::Single {
                        amount: min,
                        currency: currency.to_string(),
                        period: Self::resolve_period(period, default_period),
                    }
                } else {
                    Budget::Range {
                        min,
                        max,
                        currency: currency.to_string(),
                        period: Self::resolve_period(period, default_period),
                    }
                });
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_budget_parse_nofluff() {
        let b = Budget::parse("7 069 – 9 426 EUR", Some("mo")).unwrap();
        assert_eq!(b.to_string(), "7069 - 9426 EUR/mo");
    }

    #[test]
    fn test_budget_parse_nofluff_nbsp() {
        let b = Budget::parse("7\u{00a0}069 – 9\u{00a0}426 EUR", Some("mo")).unwrap();
        assert_eq!(b.to_string(), "7069 - 9426 EUR/mo");
    }

    #[test]
    fn test_budget_parse_upwork_hourly() {
        let b = Budget::parse("$50-$100/hr", Some("hr")).unwrap();
        assert_eq!(b.to_string(), "50 - 100 USD/hr");
    }

    #[test]
    fn test_budget_parse_upwork_fixed() {
        let b = Budget::parse("$5,000", None).unwrap();
        assert_eq!(b.to_string(), "5000 USD");
    }

    #[test]
    fn test_budget_parse_pln() {
        let b = Budget::parse("15 000 – 20 000 PLN", Some("mo")).unwrap();
        assert_eq!(b.to_string(), "15000 - 20000 PLN/mo");
    }

    #[test]
    fn test_budget_parse_euro_prefix() {
        let b = Budget::parse("€50-€100", Some("mo")).unwrap();
        assert_eq!(b.to_string(), "50 - 100 EUR/mo");
    }

    #[test]
    fn test_budget_parse_to_range() {
        let b = Budget::parse("$130,530 to 221,920 USD", Some("hr")).unwrap();
        assert_eq!(b.to_string(), "130530 - 221920 USD/hr");
    }

    #[test]
    fn test_budget_parse_nofluff_space_separated_numbers() {
        let b = Budget::parse("15 000 – 18 000 PLN", Some("mo")).unwrap();
        assert_eq!(b.to_string(), "15000 - 18000 PLN/mo");
    }

    #[test]
    fn test_budget_parse_upwork_hourly_with_period() {
        let b = Budget::parse("$125 - $200/hr", Some("hr")).unwrap();
        assert_eq!(b.to_string(), "125 - 200 USD/hr");
    }

    #[test]
    fn test_budget_parse_unknown_returns_none() {
        assert!(Budget::parse("Negotiable", None).is_none());
        assert!(Budget::parse("", None).is_none());
    }

    #[test]
    fn test_budget_parse_k_suffix() {
        let b = Budget::parse("$100k", Some("year")).unwrap();
        assert_eq!(b.to_string(), "100000 USD/year");
    }

    #[test]
    fn test_budget_parse_k_range() {
        let b = Budget::parse("$120k - $150k", Some("year")).unwrap();
        assert_eq!(b.to_string(), "120000 - 150000 USD/year");
    }

    #[test]
    fn test_budget_parse_k_uppercase() {
        let b = Budget::parse("€80K", Some("year")).unwrap();
        assert_eq!(b.to_string(), "80000 EUR/year");
    }

    #[test]
    fn test_budget_parse_efinancialcareers_usd_per_annum() {
        let b = Budget::parse("USD120000 - USD140000 per annum", Some("year")).unwrap();
        assert_eq!(b.to_string(), "120000 - 140000 USD/year");
    }

    #[test]
    fn test_budget_parse_efinancialcareers_gbp_per_annum() {
        let b = Budget::parse("GBP90000 - GBP110000 per annum", Some("year")).unwrap();
        assert_eq!(b.to_string(), "90000 - 110000 GBP/year");
    }

    #[test]
    fn test_parse_relative_time() {
        let now = Utc::now();

        let cases = [
            ("20m ago", chrono::Duration::minutes(20)),
            ("20 minutes ago", chrono::Duration::minutes(20)),
            ("1h ago", chrono::Duration::hours(1)),
            ("3 hours ago", chrono::Duration::hours(3)),
            ("2d ago", chrono::Duration::days(2)),
            ("1 day ago", chrono::Duration::days(1)),
            ("3w ago", chrono::Duration::days(21)),
            ("1 week ago", chrono::Duration::days(7)),
            ("yesterday", chrono::Duration::days(1)),
            ("last quarter", chrono::Duration::days(90)),
            ("1 quarter ago", chrono::Duration::days(90)),
        ];

        for (input, expected) in cases {
            let result = parse_relative_time(input);
            assert!(
                result.is_some(),
                "expected parse_relative_time({input:?}) to succeed"
            );
            let diff = now - result.unwrap();
            assert!(
                (diff - expected).num_seconds().abs() < 2,
                "expected ~{expected:?} for {input:?}, got {diff:?}"
            );
        }

        assert!(parse_relative_time("").is_none());
        assert!(parse_relative_time("unknown").is_none());
    }

    #[test]
    fn test_parse_relative_time_special_and_long() {
        let now = Utc::now();

        let cases = [
            ("5 minutes ago", chrono::Duration::minutes(5)),
            ("1 hour ago", chrono::Duration::hours(1)),
            ("3 hours ago", chrono::Duration::hours(3)),
            ("yesterday", chrono::Duration::days(1)),
            ("2 days ago", chrono::Duration::days(2)),
            ("last week", chrono::Duration::days(7)),
            ("3 weeks ago", chrono::Duration::days(21)),
            ("last month", chrono::Duration::days(30)),
            ("2 months ago", chrono::Duration::days(60)),
            ("last quarter", chrono::Duration::days(90)),
            ("1 quarter ago", chrono::Duration::days(90)),
        ];

        for (input, expected_duration) in cases {
            let result = parse_relative_time(input);
            assert!(
                result.is_some(),
                "expected parse_relative_time({input:?}) to succeed"
            );
            let diff = now - result.unwrap();
            assert!(
                (diff - expected_duration).num_seconds().abs() < 2,
                "expected ~{expected_duration:?} for {input:?}, got {diff:?}"
            );
        }
    }

    #[test]
    fn test_parse_relative_time_with_prefixes() {
        let now = Utc::now();

        let cases = [
            ("Posted 5m ago", chrono::Duration::minutes(5)),
            ("Posted 1 hour ago", chrono::Duration::hours(1)),
            ("viewed 2h ago", chrono::Duration::hours(2)),
            ("last viewed by client: 3d ago", chrono::Duration::days(3)),
            ("Last Viewed By Client 1w ago", chrono::Duration::days(7)),
        ];

        for (input, expected) in cases {
            let result = parse_relative_time(input);
            assert!(
                result.is_some(),
                "expected parse_relative_time({input:?}) to succeed"
            );
            let diff = now - result.unwrap();
            assert!(
                (diff - expected).num_seconds().abs() < 2,
                "expected ~{expected:?} for {input:?}, got {diff:?}"
            );
        }
    }

    #[tokio::test]
    async fn test_classify_language_detects_english() {
        let svc = LanguageService::new();
        let raw = Data::Upwork {
            detail: UpworkJobDetail {
                description: "We are looking for a Rust developer to build web services. Remote full-time role."
                    .to_string(),
                ..Default::default()
            },
        };
        let job = NewJob {
            platform: Platform::Upwork,
            external_id: "ext".to_string(),
            title: "Rust Developer".to_string(),
            url: "https://example.com".to_string(),
            budget: None,
            tags: Vec::new(),
            raw,
            company: None,
            created_at: Utc::now(),
            remote: true,
        };
        let en = classify_language(&svc, &job)
            .await
            .expect("language classification should succeed");
        assert!(en);
    }

    #[test]
    fn test_advert_text_does_not_duplicate_detail_description() {
        let desc = "Build distributed systems with Rust and Kafka.".to_string();
        let raw = Data::Nofluffjobs {
            detail: NoFluffJobDetail {
                description: desc.clone(),
                requirements: desc.clone(),
                ..Default::default()
            },
        };
        let job = NewJob {
            platform: Platform::NoFluffJobs,
            external_id: "nf-dedup".to_string(),
            title: "Senior Rust Engineer".to_string(),
            url: "https://example.com/nf-dedup".to_string(),
            budget: None,
            tags: Vec::new(),
            raw,
            company: None,
            created_at: Utc::now(),
            remote: true,
        };
        let text = job.advert_text();
        let count = text.matches(&desc).count();
        assert_eq!(
            count, 1,
            "description duplicated in detail fields should appear once in advert_text, got: {text}"
        );
    }

    #[test]
    fn test_advert_text_includes_nofluff_skills() {
        let raw = Data::Nofluffjobs {
            detail: NoFluffJobDetail {
                description: "Build backend services.".to_string(),
                requirements: "5 years experience.".to_string(),
                must_have: vec!["Rust".to_string(), "Kafka".to_string()],
                nice_to_have: "AWS".to_string(),
                ..Default::default()
            },
        };
        let job = NewJob {
            platform: Platform::NoFluffJobs,
            external_id: "nf1".to_string(),
            title: "Backend Engineer".to_string(),
            url: "https://example.com/nf1".to_string(),
            budget: None,
            tags: Vec::new(),
            raw,
            company: None,
            created_at: Utc::now(),
            remote: true,
        };
        let text = job.advert_text();
        assert!(
            text.contains("Rust"),
            "must_have should be embedded: {text}"
        );
        assert!(
            text.contains("Kafka"),
            "must_have should be embedded: {text}"
        );
        assert!(
            text.contains("AWS"),
            "nice_to_have should be embedded: {text}"
        );
    }

    fn other_detail() -> OtherJobDetail {
        OtherJobDetail {
            company: Some("Acme".to_string()),
            description: "Rust trading systems.".to_string(),
        }
    }

    #[test]
    fn test_other_detail_company_advert_text_and_platform() {
        let raw = Data::Other {
            detail: other_detail(),
        };
        assert_eq!(raw.company().as_deref(), Some("Acme"));
        assert_eq!(
            advert_text("Engineer", &raw),
            "Engineer Rust trading systems."
        );
        assert_eq!(Platform::Other.to_string(), "other");
        assert_eq!(Platform::from("other".to_string()), Platform::Other);
    }

    #[test]
    fn test_other_round_trips_via_serde() {
        let raw = Data::Other {
            detail: other_detail(),
        };
        let json = serde_json::to_string(&raw).unwrap();
        assert!(json.contains("\"platform\":\"other\""));
        let back: Data = serde_json::from_str(&json).unwrap();
        assert!(matches!(back, Data::Other { .. }));
    }
}
