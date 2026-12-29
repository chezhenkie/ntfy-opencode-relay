# Technical docs sweep instruction

Purpose: apply the technical-docs rule across a repository without deleting the parts of its technical documents that must stay. Use this as the checklist for a sweep and for reviewing one.

## Rule

Technical documents describe the system, not agent sessions or the person running them. They carry no diary entries, dates, release version history, live-host or machine state, decision history or personal references. Those belong only in the declared records listed under Left alone. One page carries one current picture: no before/after duplicate diagrams and no proposed state column.

## Clean

Remove only the sentence or clause that carries one of these:

- Dates, dated observations and dated verification records.
- Release version history, release narrative and claims tied to a specific past or live host/install. Rewrite a still-true fact in general terms (the general install type or configuration) instead of naming the live host.
- Decision diary: dated decisions, rejected-alternative history and session narrative.
- Personal references and mention of the owner.
- Historical sections describing components that no longer exist, where the rest of the page already carries the current picture.

Also during a sweep:

- Rewrite an open-work page to open and deferred items only; drop completed items and their dated status lines.
- Remove verification logs and history from operations pages, keeping the current behaviour, commands and checks.
- Rewrite a diagram or hand-built page as one current picture with one detail map and one links table; no before/now, no proposed state column, no release text.
- Update labels and link titles that pointed at the old page name or topic.

## Left alone (do not touch)

- Declared records, where dated history, decisions and version narrative are allowed: the changelog, the agent/decision notes file, and any spec declared as a decision log or porting-research record.
- Development phases, rollout lists and rollback, implementation steps, migration steps and plans, build-phase lists, section numbering, headings, tables, counts, test lists and spec rules stay. Edit out only the sentence or clause that carries a cleaned item; keep the section.
- Local, gitignored or intentionally uncommitted lines stay uncommitted.
- No commit unless explicitly instructed; stage explicit paths only.

## Restore over-removals

A sweep must be reviewed. Restore any of the following removed by mistake:

- Rollout phases and rollback.
- Migration plan steps and the Migration heading.
- Implementation steps.
- Build phases and their section numbers.
- Phase status tables (columns Step, State, Evidence), with version-free evidence.
- Tables, counts, test lists and spec rules.

Also fix dangling references left by removals (a status line pointing at a section that was removed), and restore counts with the value checked against the source (for example, a route count checked against the code). A table column label such as `owner` is a role label, not a personal reference; keep table headers.

## Review checklist

1. Every removed line is a date, version fact, live-host or machine-state reference, decision diary or personal reference, or a historical section covered by the one-current-picture rule.
2. Records listed under Left alone are untouched.
3. Over-removals are restored and no heading, table, phase or step is lost.
4. Generated pages are regenerated after the last markdown edit.
5. Run the repository's documentation gates: link check, secrets scan, site build, and any other doc checks the repo defines.
