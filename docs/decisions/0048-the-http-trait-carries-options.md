# 0048: The HTTP trait carries OPTIONS, so the core calls tus's discovery request

- Date: 2026-12-09
- Status: Accepted

## Context

`core-uploads` gave the core a call for every tus operation the server offers. One of
them, `OPTIONS /api/uploads` (`upload_options`), says which tus versions and extensions
the server speaks. The core's HTTP trait had only the six methods the API used (GET,
HEAD, POST, PUT, PATCH, DELETE), and Kotlin's OkHttp client implements the same trait.

The core speaks only tus 1.0.0, and a server that does not answers 412
`unsupported_version` to any upload request, so the uploader learns of a mismatch
without asking. The recommendation was to leave `upload_options` uncalled, listed in
`api::NOT_HERE` with that reason, and to leave the trait as it was.

## Decision

The owner chose to add `HttpMethod::Options` to the trait and give the core an
`upload_options()` call, with `hoard-dev upload-options`, so that every operation of the
OpenAPI document has its call. The uploader itself does not call it.

## Consequences

- `api::NOT_HERE` is empty: no operation of the document is left without a call.
- Every implementation of the trait sends OPTIONS. The reqwest and memory clients map
  it; OkHttp takes the method's name, so the Kotlin client needed no change. The
  contract case `every_method_arrives` sends it on all three.
- A Kotlin implementation written later must handle the seventh method.
