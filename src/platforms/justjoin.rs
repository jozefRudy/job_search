use super::html;
use crate::browser::BrowserManager;
use crate::db::{Db, UpsertResult};
use crate::language::LanguageService;
use crate::models::{Data, JustjoinJobDetail, JustjoinSkill, NewJob, Platform, classify_language};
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

const API_BASE: &str = "https://justjoin.it/api/candidate-api";
const USER_AGENT: &str = "Mozilla/5.0 (compatible; JobSearch/1.0)";

#[derive(Debug, Clone, Deserialize, Default)]
struct RawLocation {
    #[serde(default)]
    city: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
struct RawLanguage {
    #[serde(default)]
    code: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RawEmploymentType {
    #[serde(default)]
    currency: String,
    #[serde(default)]
    unit: String,
    #[serde(default)]
    from_per_unit: Option<f64>,
    #[serde(default)]
    to_per_unit: Option<f64>,
}

#[derive(Debug, Clone, Deserialize, Default)]
struct RawSkill {
    #[serde(default)]
    name: String,
    #[serde(default)]
    level: Option<i64>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RawJustjoinOffer {
    #[serde(default)]
    guid: String,
    #[serde(default)]
    slug: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    company_name: String,
    #[serde(default)]
    workplace_type: String,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    apply_method: Option<String>,
    #[serde(default)]
    apply_url: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RawJustjoinDetail {
    #[serde(default)]
    id: String,
    #[serde(default)]
    slug: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    company_name: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    city: String,
    #[serde(default)]
    locations: Vec<RawLocation>,
    #[serde(default)]
    employment_types: Vec<RawEmploymentType>,
    #[serde(default)]
    experience_level: String,
    #[serde(default)]
    workplace_type: String,
    #[serde(default)]
    required_skills: Vec<RawSkill>,
    #[serde(default)]
    nice_to_have_skills: Vec<RawSkill>,
    #[serde(default)]
    languages: Vec<RawLanguage>,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    apply_url: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
struct OffersMeta {
    #[serde(default, rename = "totalItems")]
    total_items: usize,
}

#[derive(Debug, Deserialize, Default)]
struct OffersPage {
    #[serde(default)]
    data: Vec<RawJustjoinOffer>,
    #[serde(default)]
    meta: OffersMeta,
}

pub struct JustjoinScraper {
    client: Client,
    lang: LanguageService,
}

impl JustjoinScraper {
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

    fn page_url(base: &str, from: usize) -> Result<String> {
        let mut url = url::Url::parse(base)?;
        let mut pairs: Vec<(String, String)> = url
            .query_pairs()
            .filter(|(key, _)| key != "from")
            .map(|(key, value)| (key.into_owned(), value.into_owned()))
            .collect();
        pairs.push(("from".to_string(), from.to_string()));
        url.set_query(None);
        for (key, value) in &pairs {
            url.query_pairs_mut().append_pair(key, value);
        }
        Ok(url.into())
    }

    async fn fetch_offers_page(&self, url: &str) -> Result<(Vec<RawJustjoinOffer>, usize)> {
        let response = self
            .client
            .get(url)
            .header("Accept", "application/json")
            .header("Referer", "https://justjoin.it/")
            .send()
            .await
            .context("justjoin offers request failed")?;
        if !response.status().is_success() {
            bail!(
                "justjoin offers request failed with status {}",
                response.status()
            );
        }
        let page: OffersPage = response
            .json()
            .await
            .context("failed to parse justjoin offers response")?;
        Ok((page.data, page.meta.total_items))
    }

    async fn fetch_detail(&self, slug: &str) -> Result<RawJustjoinDetail> {
        let response = self
            .client
            .get(format!("{API_BASE}/offers/{slug}"))
            .header("Accept", "application/json")
            .header("Referer", "https://justjoin.it/")
            .send()
            .await
            .context("justjoin detail request failed")?;
        if !response.status().is_success() {
            bail!(
                "justjoin detail request failed with status {}",
                response.status()
            );
        }
        response
            .json()
            .await
            .context("failed to parse justjoin detail response")
    }

    /// List endpoint lacks descriptions, so details are fetched one by one.
    #[must_use]
    fn offer_to_job(offer: &RawJustjoinOffer, detail: &RawJustjoinDetail) -> NewJob {
        let external_id = if offer.guid.is_empty() {
            if detail.id.is_empty() {
                offer.slug.clone()
            } else {
                detail.id.clone()
            }
        } else {
            offer.guid.clone()
        };
        let slug = if offer.slug.is_empty() {
            detail.slug.as_str()
        } else {
            offer.slug.as_str()
        };
        let title = if offer.title.is_empty() {
            detail.title.clone()
        } else {
            offer.title.clone()
        };
        let company = if detail.company_name.is_empty() {
            offer.company_name.clone()
        } else {
            detail.company_name.clone()
        };
        let posted_at = detail
            .published_at
            .as_deref()
            .or(offer.published_at.as_deref())
            .map_or_else(Utc::now, parse_datetime);
        let locations = location_names(&detail.locations, &detail.city);
        let required_skills = detail
            .required_skills
            .iter()
            .map(|s| JustjoinSkill {
                name: s.name.clone(),
                level: s.level,
            })
            .collect::<Vec<_>>();
        let nice_to_have_skills = detail
            .nice_to_have_skills
            .iter()
            .map(|s| JustjoinSkill {
                name: s.name.clone(),
                level: s.level,
            })
            .collect::<Vec<_>>();
        let tags = skill_tags(&required_skills, &nice_to_have_skills);
        let description = html::html_to_md(&detail.body).unwrap_or_default();
        let budget = budget_from(&detail.employment_types);

        NewJob {
            platform: Platform::Justjoin,
            external_id,
            title,
            url: format!("https://justjoin.it/job-offer/{slug}"),
            budget: budget.clone(),
            tags,
            raw: Data::Justjoin {
                detail: JustjoinJobDetail {
                    company: company.clone(),
                    city: detail.city.clone(),
                    locations,
                    workplace_type: detail.workplace_type.clone(),
                    experience_level: detail.experience_level.clone(),
                    salary: budget,
                    required_skills,
                    nice_to_have_skills,
                    languages: detail
                        .languages
                        .iter()
                        .map(|l| l.code.clone())
                        .filter(|c| !c.is_empty())
                        .collect(),
                    apply_method: offer.apply_method.clone(),
                    apply_url: detail.apply_url.clone().or_else(|| offer.apply_url.clone()),
                    description,
                    posted_at,
                },
            },
            company: (!company.is_empty()).then_some(company),
            created_at: posted_at,
            remote: detail.workplace_type.eq_ignore_ascii_case("remote")
                || offer.workplace_type.eq_ignore_ascii_case("remote"),
        }
    }

    /// Paginate with `from` only (API default page size is 10; no `itemsCount`).
    pub async fn fetch(&self, db: &Db, url: &str, pause_ms: u64) -> Result<FetchState> {
        let mut state = FetchState::new();
        let _guard = CursorGuard::new();
        let mut from = 0usize;
        let mut seen: HashSet<String> = HashSet::new();

        loop {
            let page_url = Self::page_url(url, from)?;
            let (offers, total) = self.fetch_offers_page(&page_url).await?;
            let total = (total > 0).then_some(total);
            let page_len = offers.len();
            if page_len == 0 {
                break;
            }
            for offer in &offers {
                if offer.slug.is_empty() {
                    state.inc_skipped();
                    continue;
                }
                let external_id = if offer.guid.is_empty() {
                    offer.slug.clone()
                } else {
                    offer.guid.clone()
                };
                if !seen.insert(external_id.clone()) {
                    continue;
                }
                if db
                    .find_job_id(&Platform::Justjoin, &external_id)
                    .await?
                    .is_some()
                {
                    state.inc_existing();
                    eprint!("{}", state.progress_line(total, &offer.title));
                    continue;
                }
                if db.is_rejected(&Platform::Justjoin, &external_id).await? {
                    state.inc_skipped();
                    eprint!("{}", state.progress_line(total, &offer.title));
                    continue;
                }

                sleep(Duration::from_millis(pause_ms)).await;
                let detail = match self.fetch_detail(&offer.slug).await {
                    Ok(detail) => detail,
                    Err(e) => {
                        eprintln!(
                            "    Warning: failed to fetch JustJoin detail for {}: {}",
                            offer.slug, e
                        );
                        state.inc_skipped();
                        continue;
                    }
                };
                let job = Self::offer_to_job(offer, &detail);
                if classify_language(&self.lang, &job).await? {
                    match db.upsert_job(&job).await? {
                        UpsertResult::New(_) => state.inc_new(),
                        UpsertResult::Updated(_) => state.inc_existing(),
                        UpsertResult::Duplicate(_) => {
                            state.inc_existing();
                            db.mark_rejected(&Platform::Justjoin, &external_id, "duplicate")
                                .await?;
                        }
                    }
                } else {
                    state.inc_skipped();
                    db.mark_rejected(&Platform::Justjoin, &external_id, "non_english")
                        .await?;
                }
                eprint!("{}", state.progress_line(total, &job.title));
            }
            from += page_len;
        }
        eprintln!();
        Ok(state)
    }
}

impl Default for JustjoinScraper {
    fn default() -> Self {
        Self::new(LanguageService::new())
    }
}

#[async_trait]
impl PlatformClient for JustjoinScraper {
    fn name(&self) -> &'static str {
        "justjoin"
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

fn parse_datetime(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).map_or_else(|_| Utc::now(), |d| d.with_timezone(&Utc))
}

fn location_names(locations: &[RawLocation], city: &str) -> Vec<String> {
    let mut names: Vec<String> = locations
        .iter()
        .map(|l| l.city.clone())
        .filter(|c| !c.is_empty())
        .collect();
    if names.is_empty() && !city.is_empty() {
        names.push(city.to_string());
    }
    names
}

fn skill_tags(required: &[JustjoinSkill], nice: &[JustjoinSkill]) -> Vec<String> {
    let mut seen = HashSet::new();
    required
        .iter()
        .chain(nice.iter())
        .map(|s| s.name.trim())
        .filter(|n| !n.is_empty() && seen.insert(n.to_lowercase()))
        .map(str::to_string)
        .collect()
}

fn budget_from(types: &[RawEmploymentType]) -> Option<String> {
    let employment = ["USD", "EUR"]
        .iter()
        .find_map(|currency| {
            types
                .iter()
                .find(|e| e.currency.eq_ignore_ascii_case(currency))
        })
        .or_else(|| types.first())?;
    let from = employment.from_per_unit?;
    let to = employment.to_per_unit?;
    Some(format!(
        "{from:.0} - {to:.0} {}/{}",
        employment.currency, employment.unit
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_offers_page_reads_total_items() {
        let page: OffersPage =
            serde_json::from_str(r#"{"data": [], "meta": {"from": 0, "totalItems": 1173}}"#)
                .expect("page parses");
        assert_eq!(page.meta.total_items, 1173);
    }

    #[test]
    fn test_budget_prefers_usd_then_eur_then_first() {
        let entry = |currency: &str, from: f64, to: f64| RawEmploymentType {
            currency: currency.to_string(),
            unit: "Hour".to_string(),
            from_per_unit: Some(from),
            to_per_unit: Some(to),
        };
        let all = vec![
            entry("PLN", 100.0, 120.0),
            entry("EUR", 30.0, 40.0),
            entry("USD", 35.0, 45.0),
        ];
        assert_eq!(budget_from(&all).as_deref(), Some("35 - 45 USD/Hour"));
        let eur = vec![entry("PLN", 100.0, 120.0), entry("EUR", 30.0, 40.0)];
        assert_eq!(budget_from(&eur).as_deref(), Some("30 - 40 EUR/Hour"));
        let fallback = vec![entry("PLN", 100.0, 120.0)];
        assert_eq!(
            budget_from(&fallback).as_deref(),
            Some("100 - 120 PLN/Hour")
        );
    }

    #[test]
    fn test_budget_rounds_float_values() {
        let original = RawEmploymentType {
            currency: "PLN".to_string(),
            unit: "Hour".to_string(),
            from_per_unit: Some(155.0),
            to_per_unit: Some(170.0),
        };
        let usd_conversion = RawEmploymentType {
            currency: "USD".to_string(),
            unit: "Hour".to_string(),
            from_per_unit: Some(37.879_713_580_488_28),
            to_per_unit: Some(41.545_492_314_083_92),
        };
        let eur_conversion = RawEmploymentType {
            currency: "EUR".to_string(),
            unit: "Hour".to_string(),
            from_per_unit: Some(34.913_841_648_834_31),
            to_per_unit: Some(38.292_600_518_076_34),
        };
        let types = vec![original, usd_conversion, eur_conversion];
        assert_eq!(budget_from(&types).as_deref(), Some("38 - 42 USD/Hour"));
    }

    #[test]
    fn test_page_url_appends_from() {
        let page = JustjoinScraper::page_url(
            "https://justjoin.it/api/candidate-api/offers?remoteWorkOptions=remote&categories=net&experienceLevels=senior",
            10,
        )
        .expect("page URL builds");
        assert!(page.contains("remoteWorkOptions=remote"));
        assert!(page.contains("categories=net"));
        assert!(page.contains("experienceLevels=senior"));
        assert!(page.contains("from=10"));

        let replaced = JustjoinScraper::page_url(
            "https://justjoin.it/api/candidate-api/offers?remoteWorkOptions=remote&from=99",
            20,
        )
        .expect("page URL builds");
        assert!(replaced.contains("from=20"));
        assert!(!replaced.contains("from=99"));
        assert_eq!(replaced.matches("from=").count(), 1);
    }

    #[test]
    fn test_offer_to_job_maps_fields() {
        let offer: RawJustjoinOffer = serde_json::from_str(
            r#"{
                "guid": "guid-1",
                "slug": "acme-senior-net-engineer-warszawa-net",
                "title": "Senior .NET Engineer",
                "companyName": "Acme",
                "city": "Warszawa",
                "locations": [{"city": "Warszawa", "slug": "acme"}],
                "employmentTypes": [{
                    "from": 5544.0,
                    "fromPerUnit": 33.0,
                    "to": 6720.0,
                    "toPerUnit": 40.0,
                    "currency": "EUR",
                    "currencySource": "original",
                    "type": "b2b",
                    "unit": "Hour",
                    "gross": false
                }],
                "experienceLevel": "senior",
                "workplaceType": "remote",
                "requiredSkills": [{"name": ".Net", "level": 4}, {"name": "Azure", "level": 3}],
                "niceToHaveSkills": [{"name": "Rust"}],
                "languages": [{"code": "en", "level": "C1"}],
                "publishedAt": "2026-12-17T16:05:14.3212781Z",
                "applyMethod": "external",
                "applyUrl": "https://example.com/apply"
            }"#,
        )
        .expect("offer fixture parses");
        let detail: RawJustjoinDetail = serde_json::from_str(
            r#"{
                "id": "guid-1",
                "slug": "acme-senior-net-engineer-warszawa-net",
                "title": "Senior .NET Engineer",
                "companyName": "Acme",
                "body": "<p>Build <strong>great</strong> things.</p>",
                "city": "Warszawa",
                "locations": [{"city": "Warszawa", "slug": "acme"}],
                "employmentTypes": [{
                    "from": 5544.0,
                    "fromPerUnit": 33.0,
                    "to": 6720.0,
                    "toPerUnit": 40.0,
                    "currency": "EUR",
                    "currencySource": "original",
                    "type": "b2b",
                    "unit": "Hour",
                    "gross": false
                }],
                "experienceLevel": "senior",
                "workplaceType": "remote",
                "requiredSkills": [{"name": ".Net", "level": 4}, {"name": "Azure", "level": 3}],
                "niceToHaveSkills": [{"name": "Rust"}],
                "languages": [{"code": "en", "level": "C1"}],
                "publishedAt": "2026-12-17T16:05:14.3212781Z",
                "applyUrl": "https://example.com/apply"
            }"#,
        )
        .expect("detail fixture parses");

        let job = JustjoinScraper::offer_to_job(&offer, &detail);
        assert_eq!(job.platform, Platform::Justjoin);
        assert_eq!(job.external_id, "guid-1");
        assert_eq!(job.company.as_deref(), Some("Acme"));
        assert_eq!(
            job.url,
            "https://justjoin.it/job-offer/acme-senior-net-engineer-warszawa-net"
        );
        assert!(job.remote);
        assert_eq!(job.budget.as_deref(), Some("33 - 40 EUR/Hour"));
        assert_eq!(job.tags, vec![".Net", "Azure", "Rust"]);
        assert_eq!(job.created_at.timestamp(), 1_797_523_514);
        let Data::Justjoin { detail } = &job.raw else {
            panic!("expected justjoin data");
        };
        assert_eq!(detail.company, "Acme");
        assert_eq!(detail.experience_level, "senior");
        assert_eq!(detail.salary.as_deref(), Some("33 - 40 EUR/Hour"));
        assert_eq!(detail.apply_method.as_deref(), Some("external"));
        assert_eq!(
            detail.apply_url.as_deref(),
            Some("https://example.com/apply")
        );
        assert!(detail.description.contains("great"));
        assert!(!detail.description.contains("<strong>"));
        assert_eq!(detail.required_skills.len(), 2);
    }
}
