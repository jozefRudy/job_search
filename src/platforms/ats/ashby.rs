use anyhow::Context;
use serde::Deserialize;

/// Subset of ashby's public posting-API payload (`?includeCompensation=true`).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub id: String,
    pub title: String,
    pub department: Option<String>,
    pub team: Option<String>,
    pub location: Option<String>,
    pub secondary_locations: Vec<SecondaryLocation>,
    pub published_at: Option<chrono::DateTime<chrono::Utc>>,
    pub is_listed: Option<bool>,
    pub is_remote: Option<bool>,
    pub job_url: String,
    pub description_html: Option<String>,
    pub compensation: Option<Compensation>,
}

#[derive(Debug, Deserialize)]
pub struct SecondaryLocation {
    pub location: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Compensation {
    pub compensation_tier_summary: Option<String>,
    pub scrapeable_compensation_salary_summary: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct Response {
    pub jobs: Vec<Job>,
}

/// All postings on an ashby board, unlisted ones included.
pub async fn fetch(client: &reqwest::Client, token: &str) -> anyhow::Result<Vec<Job>> {
    let url =
        format!("https://api.ashbyhq.com/posting-api/job-board/{token}?includeCompensation=true");
    let response = client
        .get(&url)
        .header("User-Agent", "jobsearch")
        .send()
        .await
        .with_context(|| format!("fetching {url}"))?
        .error_for_status()?
        .json::<Response>()
        .await?;

    Ok(response.jobs)
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Ashby;

#[async_trait::async_trait]
impl super::AtsClient for Ashby {
    fn platform(&self) -> crate::models::Platform {
        crate::models::Platform::Ashby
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
            .filter(|job| job.is_listed.unwrap_or(true))
            .map(|job| {
                let location_names: Vec<String> = job
                    .location
                    .into_iter()
                    .chain(job.secondary_locations.into_iter().map(|l| l.location))
                    .collect();
                let budget = job.compensation.and_then(|c| {
                    c.scrapeable_compensation_salary_summary
                        .or(c.compensation_tier_summary)
                });
                crate::models::NewJob {
                    platform: crate::models::Platform::Ashby,
                    external_id: format!("{token}:{}", job.id),
                    title: job.title,
                    url: job.job_url,
                    budget,
                    tags: job.department.into_iter().chain(job.team).collect(),
                    raw: crate::models::Data::Ashby {
                        detail: crate::models::AtsJobDetail {
                            company: company.to_string(),
                            description: job
                                .description_html
                                .as_deref()
                                .and_then(crate::platforms::html::html_to_md)
                                .unwrap_or_default(),
                            location_names,
                        },
                    },
                    company: Some(company.to_string()),
                    created_at: job.published_at.unwrap_or_else(chrono::Utc::now),
                    remote: job.is_remote.unwrap_or(false),
                }
            })
            .collect())
    }
}
