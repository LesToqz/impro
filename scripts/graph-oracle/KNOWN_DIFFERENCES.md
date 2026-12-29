# Known differences from the reference graph logic

The differential run (`run.sh`) compares the engine with the reference on
synthetic trees, scripted live edits, a link-parse corpus, hostile preferences
and two real trees. Everything below is deliberate; `known.json` lists the
classes the comparison tolerates, K3 is modelled in `oracle.py`, and K4 is in the
goldens only (see below).

| id | difference | reason |
| --- | --- | --- |
| K1 | Imports are read from Python files that do not parse (syntax errors, Python 2 code); the reference reads none from such a file. | A half-typed file keeps its other links while it is being edited; a live graph should not drop edges on every keystroke. |
| K2 | `<br>`-style tags and other `<word>` text without a dot are not Markdown autolinks. The reference treats them as link targets (`oracle.py` filters them out of its side). | They are markup, not references; the reference creates unresolved nodes named `br`, `div`... |
| K3 | An attachment larger than the size cap stays a resolvable node (without searchable text). The reference drops it. | A link to a large image or PDF should resolve rather than show as missing (`oracle.py: keep_large_attachments`). |
| K4 | With strict filters, a missing target has to match the query like a file. The reference keeps every missing target that a file of the project refers to. | The graph's filter is strict, so a search for one note also showed all missing files, which look like results. "Hide missing targets" still hides them all. |

K4 is newer than the last differential run. The 257 strict runs with a query in
the goldens whose answer it changed have the engine's answer (taken on a
case-sensitive folder); all other runs are the reference's. `oracle.py` does not
model K4 yet, so `run.sh` reports those runs and `freeze.py` would write the
reference's answers back.

Before K4 everything else matched: 49,827 comparisons, 0 unexplained. Behaviour changes
the engine took from the reference are covered by the goldens in
`crates/impro-graph/tests/golden`: only the reference's languages produce
import edges (Rust `mod`/`use` and shell `source` do not), an unfielded regex
is searched in `path\nlabel\ncontent` as one text, and a file's time is the
older of its change and modified time on Unix.
