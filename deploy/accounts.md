<!--
BBS TARGET: docs/accounts.md
Two rows; the doc that answers "who can sign in to what".
[CONFIRM] both anchors on the day.
-->

<!-- ROW 1 — WHERE: the "What an invited user gets" table, after Ido's row. -->
| IWillDo | nothing until added to the `iwilldo-users` group (Authentik → Directory → Groups → `iwilldo-users` → Users → Add existing user). Then the apps' sign-in works (sync needs Tailscale on Headscale). A new user gets an empty personal space; sharing is by invitation: a space's owner invites them by Authentik username in the app's Settings, and the invite binds at their next sign-in |

<!-- ROW 2 — WHERE: the "How idan is admin in each service" table, after Ido's row. -->
| IWillDo | no admin role in the app: every member of a space can edit, and only a space's owner manages its members and deletes it. Server administration is the `iwilldo-server` CLI in the container (agent tokens, `rotate-server-id`, `reset-dataset`, `import-wbd`); idan is in `iwilldo-users` (`headscale-oidc.yaml`) | yes | — |
