use crate::config::TypesafeConfig;
use crate::region::Region;
use anyhow::{Context, Result, bail, ensure};
use patterns::limits::ConcurrencyLimits;
use patterns::systemone::{Noul, QuestionMap, SharedSystemOne, noul};
use serde_json::json;
use std::collections::BTreeMap;

/// Questions per request; the SystemOne wire limit.
const BATCH: usize = 32;
/// Probability above which an answer counts as yes.
const THRESHOLD: f32 = 0.5;

/// Asks the judgement model whether a location allows a user's region.
pub struct Judge {
    client: SharedSystemOne,
}

impl Judge {
    pub fn new(cfg: &TypesafeConfig) -> Result<Self> {
        let api_key = std::env::var(&cfg.api_key_env)
            .with_context(|| format!("environment variable {} is not set", cfg.api_key_env))?;
        if api_key.trim().is_empty() {
            bail!("environment variable {} is empty", cfg.api_key_env);
        }
        Ok(Self {
            client: SharedSystemOne::new(
                cfg.base_url.trim_end_matches('/').to_string(),
                api_key,
                cfg.model.clone(),
                ConcurrencyLimits {
                    max_concurrent_calls: super::BOARD_CONCURRENCY,
                    ..ConcurrencyLimits::default()
                },
            ),
        })
    }

    /// Healthcheck: the model agrees on two obvious locations.
    ///
    /// One request, run once per ingest before any fetching, so a wrong key,
    /// model id or response shape fails here instead of mid-pass.
    ///
    /// # Errors
    /// If either probe location gets the wrong verdict.
    pub async fn check(&self) -> Result<()> {
        let probes: Vec<Vec<String>> = ["Remote - EU - UK", "New York, NY (Remote)", "Worldwide"]
            .map(|location| vec![location.to_string()])
            .to_vec();
        let allowed = self
            .allowed(
                &probes.iter().map(Vec::as_slice).collect::<Vec<_>>(),
                Region::Europe,
            )
            .await?;
        ensure!(
            allowed == [true, false, true],
            "judge disagrees on known locations: {probes:?} -> {allowed:?}"
        );
        Ok(())
    }

    /// One answer per posting's location list: may a candidate in `region` work there?
    pub async fn allowed(&self, locations: &[&[String]], region: Region) -> Result<Vec<bool>> {
        let mut allowed = Vec::with_capacity(locations.len());
        for chunk in locations.chunks(BATCH) {
            allowed.extend(self.ask(chunk, region).await?);
        }
        Ok(allowed)
    }

    async fn ask(&self, locations: &[&[String]], region: Region) -> Result<Vec<bool>> {
        let state: BTreeMap<String, &[String]> = locations
            .iter()
            .enumerate()
            .map(|(index, location)| (format!("q{index}"), *location))
            .collect();
        let questions: QuestionMap = state
            .keys()
            .map(|key| (key.clone(), noul(instructions(key, region))))
            .collect();

        let answers: BTreeMap<String, Noul> = self
            .client
            .evaluate_map(&json!({ "locations": &state }), &questions)
            .await?;

        state
            .iter()
            .map(|(key, location)| {
                let answer = answers
                    .get(key)
                    .with_context(|| format!("no answer for {key} ({location:?})"))?;
                Ok(answer.noul > THRESHOLD)
            })
            .collect()
    }
}

fn instructions(key: &str, region: Region) -> String {
    format!(
        r"locations.{key} is where a remote job posting says the job is open.
Could a candidate based in {region} take it?
Answer yes when it names {region}, a place inside {region}, or is unrestricted (worldwide, anywhere, global).
Answer no when it names only other places."
    )
}
