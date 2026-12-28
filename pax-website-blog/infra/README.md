# Shared website hosting

The static blog lives at `/blog/` on the website origin. The private
`pax-infra` repository manages each complete CloudFront distribution. Keep
the blog under the existing origin and retain the `blog/` prefix in object
keys. S3 website hosting resolves directory indexes. Preserve the HTTP error
status for missing articles and verify redirects for URLs without a trailing
slash. A distribution-wide SPA error fallback would hide broken blog links.

The [website publisher](../../pax-website/README.md#publish-the-website-to-staging)
excludes the blog. Keep website-only uploads, including any future deletion
step, away from both the `blog` key and `blog/*`. The blog publisher owns that
prefix alone. The website's `server_owned_prefixes` setting keeps navigation
to the blog in the browser. It does not configure CloudFront.

The versioned Wasm delivery rule applies only under `/_pax/releases/v2/`.
Blog header files under `/blog/` follow the default behavior. Test the
blog index, header, feed, sitemap and a missing article independently
after a hosting change. When reviewing blog caching, check that the cache
policy respects revalidation and the Tabi theme's `?h=` stylesheet version.

## Publication contract to implement

The local build helper currently contains no publishing commands. This contract
is the handoff for the small blog publisher and PAX-869's website integration:

1. Use AWS CLI `--profile pax` (or the existing publisher convention
   `AWS_PROFILE=pax`). Let AWS CLI resolve credentials on the authorized machine;
   scripts must not read or embed secrets. Confirm the expected account, bucket,
   distribution and current object-access/cache configuration before uploading.
2. Finalize the approved announcement's copy, date and metadata before removing
   `draft = true`. Run `python3 pax-website-blog/blog.py build` for production output.
   Reject draft/loopback preview content. Remove any website-local draft stage
   with `blog.py unstage` before its release build. A combined website/blog
   publication builds and validates both production outputs from the same
   checkout before the first upload. "Latest blog" means that checkout's approved
   production content, not an implicit fetch of unreviewed remote content.
3. Upload assets before documents/feed/sitemap under the configured
   bucket’s `blog/` prefix.
   Preserve the existing public-read access model after checking it; private
   default ACLs may make objects unreadable through the website endpoint.
   Set correct MIME types and deliberate cache headers, such as `no-cache` for
   mutable files with a CloudFront minimum TTL of zero. Query-hashed stylesheet
   names are still mutable object keys. A plain sync can skip unchanged bytes
   whose metadata needs correction; use a full copy/metadata refresh when needed.
   Any blog deletion must be deliberately scoped to the blog prefix and account
   for historical post URLs. Never clean the shared bucket root from the blog.
4. The website's root upload always excludes the blog, including in a combined
   publication. Invoke the blog publisher separately for its owned prefix. Keep
   blog-only publishing and a website-only mode that preserves existing blog
   objects; do not require a Wasm build just to publish an article.
5. After successful uploads, blog-only publication invalidates `"/blog*"` on
   the distribution selected by `PAX_WEBSITE_CLOUDFRONT_DISTRIBUTION_ID`.
   A combined publication can invalidate `"/*"` once after both uploads.
   Wait for invalidation completion, then verify live HTML and assets,
   canonical URLs, feed/sitemap, MIME/cache headers, deep links, slash handling,
   missing-page status, and unchanged homepage/AI paths. Article documents may
   mount the dedicated header bundle, but must not bootstrap the full website
   root or depend on Pax to display article content. Retain the previous complete
   outputs for recovery; multiple S3 uploads do not make an atomic release.

Before accepting the publisher changes, exercise preservation with sentinel
blog objects and a local colliding preview, with and without `--delete`; verify
that a failed blog build prevents all uploads in a combined release. Test AWS
command construction without production writes, then perform production
acceptance only during an authorized deployment.

Final copy, archive migration, old-host redirects, embedded demos and production
acceptance remain separate work. Existing Substack delivery stays in place.

## Primary references

- [S3 website directory indexes](https://docs.aws.amazon.com/AmazonS3/latest/userguide/IndexDocumentSupport.html)
- [AWS sync filters, deletion and metadata](https://docs.aws.amazon.com/cli/latest/reference/s3/sync.html)
- [CloudFront update semantics and ETags](https://docs.aws.amazon.com/cli/latest/reference/cloudfront/update-distribution.html)
- [CloudFront invalidation paths](https://docs.aws.amazon.com/AmazonCloudFront/latest/DeveloperGuide/invalidation-specifying-objects.html)
- [AWS CLI named profiles](https://docs.aws.amazon.com/cli/latest/userguide/cli-configure-files.html)
