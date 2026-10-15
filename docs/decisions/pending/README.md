# Pending decision entries

Agents write one file per slice here (`<branch-slug>.md`, heading `## D-pending: <title>`). The coordinator appends each to
`docs/DECISIONS.md` with its number when the slice is merged, then deletes the file.
