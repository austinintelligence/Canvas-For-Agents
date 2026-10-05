# Austin School protocol

`school_ingest` accepts bounded JSONL records with types `source`, `entity`,
`observation`, `claim`, `artifact`, `artifact_version`, `relationship`,
`alias`, `task`, `change`, `profile`, `recipe`, `ticket`, `raw`, and migration
state records. Provider observations should carry a source, timestamp, digest,
and (when requested) a live ticket. Tickets bind provider, operation, target,
and required payload fields; missing, expired, reused, or mismatched tickets
are rejected before entity creation.

The stdio server exposes `school`, `school_ingest`, `school_prepare`, and
`school_commit`, plus `school://now`, `school://today`, `school://tomorrow`,
`school://week`, `school://changes`, `school://health`, and templates for
`school://task/{id}`, `school://course/{id}`, `school://artifact/{id}`, and
`school://changes/{cursor}`. Prepare is a preview. Commit persists only local
claims, links, and aliases; external writes stay behind the provider's fresh
approval and readback boundary.
