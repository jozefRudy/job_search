// Fetch a job detail page and return its JSON-LD JobPosting object.
// config = { "url": detailUrl }
(async function (config) {
  const resp = await fetch(config.url, { credentials: "include" });
  if (!resp.ok) {
    return { error: `http ${resp.status}` };
  }
  const html = await resp.text();
  const re = /<script type="application\/ld\+json"[^>]*>([\s\S]*?)<\/script>/g;
  for (const match of html.matchAll(re)) {
    try {
      const data = JSON.parse(match[1]);
      if (data && data["@type"] === "JobPosting") {
        return { job: data };
      }
    } catch (_) {
      // try next JSON-LD block
    }
  }
  return { error: "no JobPosting JSON-LD" };
})(__CONFIG__)
