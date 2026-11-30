// Fetch one job detail page and pull description + skills from its Apollo state.
// Listing pages dropped `description`; only `JobListing:<id>` on /jobs/<id>-<slug>
// still carries it (markdown), plus `skills: [{__ref: "NewTag:<id>"}]`.
// Throws on any failure — the caller surfaces the message as the run error.
// config = { "url": jobUrl, "id": jobId }
(async function (config) {
  const resp = await fetch(config.url, { credentials: "include" });
  if (!resp.ok) {
    throw new Error(`http ${resp.status} for ${config.url}`);
  }
  const html = await resp.text();

  const marker = '"apolloState":{"data":{';
  const i = html.indexOf(marker);
  if (i < 0) {
    throw new Error("no apolloState — not logged in or markup changed");
  }

  // Brace-match the data object; string-aware so braces in text are ignored.
  const start = i + marker.length - 1;
  let depth = 0;
  let end = start;
  let inString = false;
  let escaped = false;
  for (; end < html.length; end++) {
    const c = html[end];
    if (inString) {
      if (escaped) escaped = false;
      else if (c === "\\") escaped = true;
      else if (c === '"') inString = false;
      continue;
    }
    if (c === '"') inString = true;
    else if (c === "{") depth++;
    else if (c === "}") {
      depth--;
      if (depth === 0) {
        end++;
        break;
      }
    }
  }
  let data;
  try {
    data = JSON.parse(html.slice(start, end));
  } catch (e) {
    throw new Error(`apolloState JSON parse failed: ${e.message}`);
  }

  const job = data[`JobListing:${config.id}`];
  if (!job) {
    throw new Error(`no JobListing:${config.id} in apolloState`);
  }
  if (typeof job.description !== "string" || job.description === "") {
    throw new Error(`empty description for job ${config.id}`);
  }

  // NewTag entries may be absent from the cache — skip unresolved refs.
  const skills = (job.skills || [])
    .map((s) => data[s?.__ref]?.displayName)
    .filter((name) => typeof name === "string" && name !== "");

  return { description: job.description, skills };
})(__CONFIG__)
