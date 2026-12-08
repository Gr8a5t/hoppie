# Memory design

## Two tiers

**Tier 1 — working memory.** Store recent turns, notes, deadlines, and habits in local SQLite. Prune recent turns after about 30 days. Keep drafts and their versions in in-memory SQLite and omit draft content from persisted turn records. [Draft flow](draft-flow.md)

**Tier 2 — long-term memory.** Access facts through a `MemoryProvider` trait. The v1 provider stores facts in the same SQLite file as the persisted working memory and uses an FTS5 keyword index. Each fact has `text`, `type`, `tags`, `created`, `last_used`, and `source_session` fields.

## Save and recall

- **Save.** Save facts explicitly when the user says “remember that…” and extract additional facts with a single summarizing LLM call per session. Run that call when the session ends or Hoppie is idle.
- **Recall.** Start recall when the turn starts, alongside STT and any LLM work that can proceed while recall runs. When assembling the prompt that uses recall, add the top few facts that fit within a size cap under “Notes about the user.”
- **Inspect and delete.** Let the user see and delete every saved fact. Remove the fact from the search index when it is deleted.

Keyword search can miss paraphrases. First add tags and synonyms at save time. Try query rewriting next. Consider embeddings only if measurements show their recall gains justify the cost.

## Optional provider

Hindsight, the memory engine used by Hermes Agent and Gary, is a candidate for a later plug-in. Its local mode needs a separate daemon with its own Postgres instance and roughly 1 GB of RAM. It makes extra LLM calls to extract memories, and its cloud mode sends turns off the machine. SQLite with FTS5 is the v1 default. Cloud memory services require explicit opt-in.

At the start of Phase 4, benchmark Hindsight against SQLite using the same comparison approach as the Piper benchmark. Measure memory use, recall quality and latency, and extra LLM calls. [Piper benchmark](tts-benchmark.md)
