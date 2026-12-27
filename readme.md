# ark session manager
***


<!-- insert logo .png/.svg -->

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
