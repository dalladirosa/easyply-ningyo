Trimmed public responses fetched with curl on 2026-11-19:

- https://boards-api.greenhouse.io/v1/boards/airbnb/jobs?content=true
- https://api.lever.co/v0/postings/leverdemo?mode=json

Only the first two Lever postings and two Greenhouse postings (including one remote)
are retained. Unrelated fields are omitted; pay is not inferred from prose.
`greenhouse-description.json` is a synthetic description fixture. The first Lever posting
also has synthetic description fields for plain-text extraction tests; these descriptions
are not part of the original public responses.
