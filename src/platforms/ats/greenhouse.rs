use anyhow::Context;

use serde::Deserialize;

/// Subset of greenhouse's board jobs payload (`?content=true`).
#[derive(Debug, Deserialize)]
pub struct Job {
    pub id: u64,
    pub title: String,
    pub absolute_url: String,
    pub first_published: Option<chrono::DateTime<chrono::Utc>>,
    pub updated_at: Option<chrono::DateTime<chrono::Utc>>,
    pub company_name: Option<String>,
    pub content: Option<String>,
    pub departments: Vec<Department>,
    pub location: Option<Location>,
}

#[derive(Debug, Deserialize)]
pub struct Department {
    pub name: String,
}

#[derive(Debug, Deserialize)]
pub struct Location {
    pub name: String,
}

#[derive(Debug, Deserialize)]
pub struct Response {
    pub jobs: Vec<Job>,
}

/// All jobs on a greenhouse board, descriptions inlined.
pub async fn fetch(client: &reqwest::Client, token: &str) -> anyhow::Result<Vec<Job>> {
    let url = format!("https://boards-api.greenhouse.io/v1/boards/{token}/jobs?content=true");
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

/// greenhouse inlines descriptions as HTML-escaped HTML.
fn html_text(escaped: &str) -> String {
    crate::platforms::html::html_to_md(&html_escape::decode_html_entities(escaped))
        .unwrap_or_default()
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Greenhouse;

#[async_trait::async_trait]
impl super::AtsClient for Greenhouse {
    fn platform(&self) -> crate::models::Platform {
        crate::models::Platform::Greenhouse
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
            .map(|job| {
                let location = job.location.map(|l| l.name);
                let remote = location
                    .as_deref()
                    .is_some_and(|l| l.to_lowercase().contains("remote"));
                crate::models::NewJob {
                    platform: crate::models::Platform::Greenhouse,
                    external_id: format!("{token}:{}", job.id),
                    title: job.title,
                    url: job.absolute_url,
                    budget: None,
                    tags: job.departments.into_iter().map(|d| d.name).collect(),
                    raw: crate::models::Data::Greenhouse {
                        detail: crate::models::AtsJobDetail {
                            company: job.company_name.unwrap_or_else(|| company.to_string()),
                            description: job.content.as_deref().map_or_default(html_text),
                            location_names: location.into_iter().collect(),
                            remote_kind: None,
                            accepted_remote_location_names: vec![],
                        },
                    },
                    company: Some(company.to_string()),
                    created_at: job
                        .first_published
                        .or(job.updated_at)
                        .unwrap_or_else(chrono::Utc::now),
                    remote,
                }
            })
            .collect())
    }
}
