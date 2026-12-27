# Offline provider metadata

The [index](index.tsv) is a compact transcription of the [27 December 2026 ledger](../../research/providers.md#per-id-starting-queue). The ledger records both feed digests. The [Models.dev license and attribution](../../research/models-dev-LICENSE.txt) apply to the source facts. Preserve that notice with the data. No SDK or authentication plugin is loaded.

Rows preserve the original feed, counts and all known API families. Priority, authentication hints and dispositions are local planning metadata. A partial row has a candidate chat mapping, a blocked row lacks a suitable coding route or needs separate subscription access, and pending covers unresolved identifiers. None implies a live connection. Per-model data comes from separately opened, bounded shards. Manual model entry stays available even without a shard.

[Plugin and gateway exceptions](plugins.tsv) are tracked independently. This covers the named compatibility queue in the design and [public provider setup guide](https://opencode.ai/docs/providers/). A managed subscription cannot be inferred from an API shape.
