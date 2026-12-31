# ark session manager
***


<!-- insert logo .png/.svg -->

## Google Antigravity CLI

Ark displays local Antigravity conversations as `gemini` and launches `agy`.
Both names work with `--provider` and `ark fwd`. This integration
doesn't read sessions from the separate Gemini CLI.

```sh
agy conversations list --limit 0
ark add <conversation-id> my-project
ark my-project
ark fwd my-project claude
ark fwd my-codex-session agy
```

Use the full conversation UUID. Ark detects the provider automatically, or
you can specify `--provider agy`. Ark reads the local summary index under
`~/.gemini/antigravity-cli/` for the title and a single local workspace.
Forwarding from Antigravity shares the title and up to five recent explicit
requests with the target provider. It requires a readable JSONL transcript.
Remote and multi-workspace conversations are unsupported.

## Reserved aliases

Ark reserves command names and shortcuts, including `help`, `ls` and `purge`.
For example, typing `Purge!` as an alias produces a validation error after
normalization. Auto-save suggests `purge-session` or `purge-session-2` if taken.

If an older alias conflicts with a command, open it from the picker or use
its native ID. Rename it with `ark update <session-id> --alias new-name`.

## Searching the session picker

Press `/` in the list or details view. Type words in any order, such as
`codex deploy` or `deploy codex`. Each word must match an alias, session ID,
provider or description. Aliases and descriptions also support fuzzy matches.
Exact aliases and IDs rank highest. Ties keep the usual starred and recent order.

- Use ↑ and ↓ to select a result, then Enter to resume immediately.
- Press Tab to keep the filter and use list shortcuts. Press / to edit it again.
- Esc clears the search or filter before closing details or quitting.
- Use ← and → to edit, Option or Ctrl with an arrow to jump words, and Home
  or End to jump to either end. Ctrl+W deletes the previous word. Ctrl+U
  clears the query and keeps search focused.

Filtered counts such as `5 of 32` appear by default. To show only the
matching count, set `show_search_counts = false` at the top level of
`~/.ark/config.toml` and reopen Ark.

## Cleaning up saved sessions

Starred sessions are always protected. Cleanup removes only Ark registry entries.
Provider transcripts stay on disk. Removing an entry loses its Ark alias and notes.

| Preview | Candidates |
| --- | --- |
| `ark prune -p` | Unstarred sessions inactive for more than 30 days |
| `ark prune --days 14 -p` | Unstarred sessions inactive for more than 14 days |
| `ark prune --missing -p` | Unstarred sessions missing from the configured provider store, regardless of age |
| `ark purge -p` | All unstarred sessions |

Use `-p` or `--preview` to review without writing. Omit the flag to review
and confirm removal. Press Enter to cancel.

LAST ACTIVE uses the last time Ark launched a resume, falling back to the
date Ark saved the session. Earlier versions didn't track opens. Check the
preview before your first cleanup, especially if you also resume sessions
directly through the provider.

Before using `--missing`, check that `CODEX_HOME` and `CLAUDE_CONFIG_DIR`
point to your usual stores. Ark checks transcript filenames, including archived
Codex sessions. It skips missing or unreadable stores. A different readable
store can make existing sessions appear missing.
