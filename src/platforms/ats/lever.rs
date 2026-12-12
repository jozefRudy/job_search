use anyhow::Context;
use serde::Deserialize;

use crate::models::Budget;

/// Subset of lever's public postings payload (`?mode=json`, a bare array).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Posting {
    pub id: String,
    pub text: String,
    pub hosted_url: String,
    pub created_at: i64,
    pub description: Option<String>,
    pub categories: Categories,
    pub workplace_type: Option<String>,
    pub salary_range: Option<SalaryRange>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Categories {
    pub team: Option<String>,
    pub all_locations: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct SalaryRange {
    pub min: f64,
    pub max: f64,
    pub currency: String,
    pub interval: Option<String>,
}

/// All postings on a lever board.
pub async fn fetch(client: &reqwest::Client, token: &str) -> anyhow::Result<Vec<Posting>> {
    let url = format!("https://api.lever.co/v0/postings/{token}?mode=json");
    let postings = client
        .get(&url)
        .header("User-Agent", "jobsearch")
        .send()
        .await
        .with_context(|| format!("fetching {url}"))?
        .error_for_status()?
        .json::<Vec<Posting>>()
        .await?;

    Ok(postings)
}

fn budget(range: SalaryRange) -> String {
    let period = match range.interval.as_deref() {
        Some("per-year-salary") => Some("yr"),
        Some("per-hour-wage") => Some("hr"),
        Some("per-week-salary") => Some("wk"),
        _ => None,
    }
    .map(std::string::ToString::to_string);
    let (min, max) = (range.min.round() as u32, range.max.round() as u32);

    if min == max {
        Budget::Single {
            amount: min,
            currency: range.currency,
            period,
        }
    } else {
        Budget::Range {
            min,
            max,
            currency: range.currency,
            period,
        }
    }
    .to_string()
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Lever;

#[async_trait::async_trait]
impl super::AtsClient for Lever {
    fn platform(&self) -> crate::models::Platform {
        crate::models::Platform::Lever
    }

    async fn fetch_board(
        &self,
        client: &reqwest::Client,
        token: &str,
        company: &str,
    ) -> anyhow::Result<Vec<crate::models::NewJob>> {
        Ok(fetch(client, token)
            .await?
            .into_iter()
            .map(|posting| {
                let categories = posting.categories;
                crate::models::NewJob {
                    platform: crate::models::Platform::Lever,
                    external_id: format!("{token}:{}", posting.id),
                    title: posting.text,
                    url: posting.hosted_url,
                    budget: posting.salary_range.map(budget),
                    tags: categories.team.into_iter().collect(),
                    raw: crate::models::Data::Lever {
                        detail: crate::models::AtsJobDetail {
                            company: company.to_string(),
                            description: posting
                                .description
                                .as_deref()
                                .and_then(crate::platforms::html::html_to_md)
                                .unwrap_or_default(),
                            location_names: categories.all_locations,
                        },
                    },
                    company: Some(company.to_string()),
                    created_at: chrono::DateTime::from_timestamp_millis(posting.created_at)
                        .unwrap_or_else(chrono::Utc::now),
                    remote: posting.workplace_type.as_deref() == Some("remote"),
                }
            })
            .collect())
    }
}
