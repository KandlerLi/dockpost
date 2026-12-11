# 9. dockpost.org is a static site in its own repository

- Status: accepted
- Date: 2026-12-11

## Context

Dockpost needed a home outside GitHub: a domain for the name, and a page that says
what Dockpost is and where to get it. `dockpost.com` was taken; `dockpost.org` was
free and suits an open-source project.

The page has no logic of its own: a description, screenshots and links to the releases
and the source. The domain also needs DNS records that the app repository has no reason
to hold.

## Decision

**`dockpost.org` is a static site, kept with its DNS zone in
[dockpost/dockpost-site](https://github.com/dockpost/dockpost-site).**

- The zone, the bucket, the CDN and the certificate are Terraform in that repository.
  A merge to `main` applies them and uploads `site/`, through a deploy role that can
  change only this zone and this bucket.
- The site is plain HTML and CSS, with a few lines of script for animations that
  `prefers-reduced-motion` turns off. No build step and no framework.
- Amazon S3 holds the files and CloudFront serves them over HTTPS, without cookies
  or analytics.
- `www.dockpost.org` serves the same site and names `dockpost.org` as its canonical
  address, instead of redirecting. A redirect needs an edge function, which is one more
  part to run for no visible gain.
- The site's documentation is its README. Its decisions are ADRs here, next to the
  app's, so the project has one place for them.

## Consequences

- The site changes without touching the app: no app CI run, no release.
- Screenshots are copies. When the UI changes noticeably, they are taken again
  and copied to both the site and this repository's `docs/screenshots/`.
- Hosting costs a few cents a month and needs no server to patch.
- A dynamic feature later, such as a search over the add-on registry, would need a
  different setup, or would run in the browser against static files.
