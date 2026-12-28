// Fetch one server-rendered search page and extract job cards from HTML.
// config = { "url": pageUrl }
(async function (config) {
  const resp = await fetch(config.url, { credentials: "include" });
  if (!resp.ok) {
    return { jobs: [], error: `http ${resp.status}` };
  }
  const html = await resp.text();
  const doc = new DOMParser().parseFromString(html, "text/html");
  const seen = new Set();
  const jobs = [];

  for (const article of doc.querySelectorAll("article")) {
    const links = [
      ...article.querySelectorAll('a[href^="/companies/"][href*="/jobs/"]'),
    ];
    if (links.length === 0) continue;
    const path = links[0].getAttribute("href");
    if (!path || seen.has(path)) continue;
    seen.add(path);

    const titleLink = links.find((a) => {
      const text = a.textContent.trim();
      return text && text !== "View job";
    });
    const time = article.querySelector("time[datetime]");
    const companyLink = [
      ...article.querySelectorAll('a[href^="/companies/"]'),
    ].find((a) => !(a.getAttribute("href") || "").includes("/jobs/"));
    const tags = [
      ...new Set(
        [...article.querySelectorAll('a[href^="/jobs/"]')]
          .map((a) => a.textContent.trim())
          .filter(Boolean),
      ),
    ];

    jobs.push({
      path,
      url: new URL(path, "https://himalayas.app").href,
      title: titleLink ? titleLink.textContent.trim() : "",
      company: companyLink ? companyLink.textContent.trim() : "",
      posted_at: time ? time.getAttribute("datetime") : null,
      tags,
    });
  }

  return { jobs };
})(__CONFIG__)
