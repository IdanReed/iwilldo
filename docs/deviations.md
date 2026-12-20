# Deviations from the fork

Every intentional divergence from the behaviour of the Ido fork (`IdanReed/Ido` @ `251ba447`) for a kept feature (PLAN.md §5), with the reason. Cut features (PLAN.md §0) are not listed here. Ported fork tests change only with an entry here.

| Id | Area | Fork behaviour | IWillDo behaviour | Reason |
|---|---|---|---|---|
| plan-1 | Descriptions | Yjs rich text; concurrent edits merge | Markdown plain text, one LWW register: the later edit wins | PLAN.md §1 "Rich text" (accepted trade-off, two users) |
| plan-2 | Times | A daily entry can carry a time and a duration | A task is planned for a day only; times and durations are dropped (archived as CSV at import) | PLAN.md §0 "Cut" |
