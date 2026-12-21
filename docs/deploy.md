# Deploying IWillDo (M5)

The M5 runbook (PLAN.md §9 M5): deploy IWillDo next to Ido, review it, migrate Ido's data, then retire Ido. The server runs as one container on the homeserver's services VM, which is configured from **BBS** (`~/local/projects/server/BasicBastardSelfhosted`). Everything BBS needs is drafted in this repo under `deploy/`: whole files, plus snippets for shared BBS files. Each snippet names its target file and its place in a header comment. These drafts were adapted from Idid's (`~/local/projects/uhabits-clone/deploy/bbs/`) **without reading BBS**, so every anchor in a shared file is marked [CONFIRM].

- **[APPROVAL]** marks every outward action: pushing a repo or a tag, publishing an image or a release, any change in BBS, `nrs-vps`/`nrs-vm`, anything Komodo deploys, pulling live data, stopping Ido. Each needs the user's explicit go. Nothing in this file has been run.
- **[CONFIRM]** marks a value or an assumption that has to be checked on the day. They are all listed in [Values to confirm](#values-to-confirm).

## What gets deployed

| Piece | Where | Auth |
|---|---|---|
| `iwilldo` container (`ghcr.io/idanreed/iwilldo-server`) | services VM, `127.0.0.1:10312` → `:8080`, data in `/mnt/fast/iwilldo` (0700, uid 1000) | — |
| `https://iwilldo.svc.idanreed.com/*` | Caddy on the tailnet, **no forward auth**, no web UI | Apps: Authentik access tokens, verified by the server against the JWKS. Claude Code: agent tokens, only on `/api/mcp` and the REST subset. `/api/health`: none |
| Authentik application `iwilldo` (provider `iwilldo`, client id `iwilldo`) | VPS blueprint `iwilldo-oidc.yaml` | Public client, Authorization Code + PKCE, rotating refresh tokens |
| Group `iwilldo-users` | VPS blueprint `headscale-oidc.yaml` | The application is bound to it |

Ido (`stacks/ido`, 10311, `ido.svc`, its confidential `ido` client, the Claude Code wiring) is untouched until step 3.

| File in this repo | BBS path |
|---|---|
| `deploy/compose.yaml` | `stacks/iwilldo/compose.yaml` |
| `deploy/egress.nix` | `stacks/iwilldo/egress.nix` |
| `deploy/authentik-iwilldo.yaml` | `headscale-vps/authentik/blueprints/custom/iwilldo-oidc.yaml` |
| `deploy/authentik-headscale-oidc.yaml` (2 hunks) | → `headscale-vps/authentik/blueprints/custom/headscale-oidc.yaml` |
| `deploy/caddy.iwilldo` | → `stacks/caddy/Caddyfile` |
| `deploy/komodo-sync-stacks.toml` | → `komodo/sync/stacks.toml` |
| `deploy/sqlite_backup` | → `nixos/backup-prepare.sh` |
| `deploy/generate-stack-dirs.py` (2 hunks) | → `nixos/generate-stack-dirs.py` |
| `deploy/gatus.yaml` | → `stacks/gatus/gatus.yaml` |
| `deploy/glance.yml` | → `stacks/util/glance.yml` |
| `deploy/services.md` | → `docs/services.md` |
| `deploy/accounts.md` (2 rows) | → `docs/accounts.md` |
| `deploy/tests-default.nix.fragment` | → `tests/default.nix` |
| `deploy/claude-code/iwilldo.nix` + `iwilldo-api`, `iwilldo-mcp-headers`, `iwilldo-tasks/SKILL.md` | `nixos-de/modules/home/` (step 3; optionally during the review) |
| `deploy/claude-code/mcp-server.json` | the `claude mcp add-json` entry (`iwilldo.nix` has the command) |

**Deliberately absent:**

- **Secrets.** There is no `secrets.sops.json`, `secrets.example.env`, `env.nix`, test fixture or `secrets/shared.sops.json` entry: the issuer, the client id and the JWKS URL are public, and a public client has no secret (Idid's reasoning; BBS's lints require the absence). The only secret is Claude Code's agent token, in `nixos-de/secrets.sops.yaml` as `iwilldo/mcp-token`, and only from step 3 (or the optional review registration).
- **Forward auth.** There is no browser UI, every client is a bearer client, and forward auth would answer the apps with a 302 that they read as a failed sync. So there are no `forward-auth.yaml` hunks, unlike Idid.
- **The pin in `tests/lib/images.nix`.** `tests/update-images.sh` writes it after the image is published.
- **`nixos/stack-dirs.nix`.** `generate-stack-dirs.sh` writes it from the `generate-stack-dirs.py` entries.

## Values to confirm

| [CONFIRM] | Draft value | Where | Notes |
|---|---|---|---|
| Port | `10312` | compose, Caddy, Gatus, services row | PLAN §1. Check that `docs/services.md` still has it free. |
| Image | `ghcr.io/idanreed/iwilldo-server:0.1.0`, digest from the workflow summary | compose, services row | Pinned by `tests/update-images.sh` as for Idid. Check whether BBS wants `@sha256:` inline instead. |
| VPS tailnet IP | `100.64.0.1` | compose `extra_hosts`, `egress.nix` | Idid's and ldap's pin for `auth.idanreed.com`. |
| Users' zone | `IWILLDO_TZ=America/Chicago` | compose | The zone `import-wbd` reads dates in, and the server's "today". It must be the zone Ido's users live in. |
| F3 settings | `IWILLDO_RATE_LIMIT`, the trusted proxy address, the event-stream cap: commented out | compose | Their names and formats come with F3 (`docs/briefs/m4-f3-security-fixes.md`). The trusted proxy is the address Caddy's connections arrive from inside the container (the stack network's gateway behind the loopback publish). |
| Log format | text (default) | compose | `IWILLDO_LOG_FORMAT=json` if the fleet ships logs to Loki. |
| Memory limit | `mem_limit: 512m` | compose | Check the fleet's convention. |
| Data dir mode | 0700, 1000:1000 | `generate-stack-dirs.py` | Check that the generator takes a `mode` key; Idid's entry produced 0755. |
| Backups | `iwilldo.db` by `sqlite_backup`; `legacy-archive/` by the file backup | `sqlite_backup` | Check that `/mnt/fast/iwilldo` is in the restic set. |
| Caddy reachability | tailnet only | `caddy.iwilldo` | Check that the `*.svc` site block binds the tailnet only (as for Ido and Idid). |
| Caddy global timeouts | no `servers { timeouts { write … } }` | `caddy.iwilldo` | A global write timeout would cut every event stream at that interval. The clients reconnect, but it adds noise. |
| Authentik `email` mapping | whatever `!Find [scopemapping, [scope_name, email]]` resolves to | blueprint | See [email_verified](#email_verified-and-the-imported-accounts): the default returns `True` up to 2025.8 and `False` from 2025.10 on. |
| Ido's `sub_mode` | `hashed_user_id` | blueprint | The imported users bind by subject only if Ido's provider issued the same `sub`. |
| Authentik user settings | users can't change their email or username (`default_user_change_email` and `default_user_change_username` false, the defaults) | — | Invites bind by username; imported accounts may bind by email. |
| Anchors in shared files | after Ido's (or Idid's) entries | every snippet | Written without reading BBS. |
| Services-table auth word | `OIDC*` | services row | `auth-column-parity` decides the word for a bearer-only service. |
| Glance tile | a link to `/api/health` | `glance.yml` | There is no web UI. Either keep the tile, link the GitHub releases page instead, or drop it. |
| Git remotes | Forgejo `idan/iwilldo` primary, GitHub `IdanReed/iwilldo` its push mirror (hosts the workflow, GHCR and the releases) | release workflow, install guide | PLAN §1. The GitHub repo must be public for anonymous GHCR pulls and for Obtainium, or both need tokens. |
| Workflow actions | `actions/checkout@v5`, `cachix/install-nix-action@v31` | `release.yml` | Pin by commit SHA before the first run. Also check that the runner still needs the "Free disk space" step. |
| Android signing | a new IWillDo key or Idid's; environment `android-release` with 4 secrets | `release.yml` | See [Android releases](#android-releases). |
| Claude Code module | the shape of `ido.nix`, the sops declaration, the MCP scope | `deploy/claude-code/iwilldo.nix` | Drafted from what `ido.nix` installs, without reading it. |
| Ido's storage | `/mnt/fast/ido` holds `db/` and `attachments/` (the container's `/data`) | trial import, step 3 | `WBD_STORAGE_PATH=/data` in the fork. |
| Keeping Ido stopped | Komodo → ido → Stop | step 3 | Check that a BBS push that doesn't touch `stacks/ido` leaves it stopped. |
| Ido's backup | `backup-prepare` dumps Ido's databases | step 3.1 | Check which `sqlite_backup` lines (or file backups) cover Ido's `db/` and `attachments/`; the cold tarball in 3.1 covers them either way. |
| T4 on the live import | the M4 dry run's comparison | step 3.4 | `wbd-diff --round-trip` replays recorded reads; the exact command for a real dump comes from the dry run. |
| Headscale | the login server URL; the policy lets invited users reach the services VM's `:443`; the partner is already a Headscale user (Idid) | `docs/install.md`, first-login safety | |
| Desktop CLI and module | `iwilldo login`/`logout`/`sync`/`status`; `programs.iwilldo` options | `docs/install.md` | C1's, not merged yet. |
| Android certificate | the release key's SHA-256 fingerprint | `docs/install.md` | Exists once the key does; pin it in `android-release` too. |
| iPhone slots | SideStore + Idid + IWillDo = 3 active apps; 3 App IDs for IWillDo | `docs/install.md` | The free Apple ID's limits are 3 active apps and 10 App IDs per 7 days. |

**Values the app builds must match.** These are already in the code (`crates/core/src/data/prefs.rs`), so the blueprint and the compose file follow them:

| | |
|---|---|
| Issuer | `https://auth.idanreed.com/application/o/iwilldo/` (trailing slash included) |
| JWKS | `https://auth.idanreed.com/application/o/iwilldo/jwks/` |
| Client id | `iwilldo` (public, no secret): `aud` contains it, `azp` is it |
| Redirects | `com.idanreed.iwilldo:/oauth2redirect` (Android, iOS); `http://127.0.0.1:<port>/callback` (TUI, GUI) |
| Scopes | `openid profile email offline_access`. Without `offline_access`, no refresh token is issued. |
| PKCE | Always S256. Authentik verifies a challenge when one is sent but does not demand one. |
| Server | `https://iwilldo.svc.idanreed.com` (sync, events, management API, `/api/mcp`, REST subset). Reached through the tailnet; signing in works anywhere. |

**Image prerequisites**, all in `nix/server.nix` and checked by the container run below: `iwilldo-server` on `PATH` (`/bin`, `PATH=/bin`), so compose's healthcheck can name it; user 1000:1000; `/data` owned by 1000; the `org.opencontainers.image.source` label `https://github.com/IdanReed/iwilldo`; no shell, no CA bundle needed (webpki roots compiled in), no tzdata needed (chrono-tz compiled in).

## Step 1: deploy alongside Ido

The shell aliases (`nrs-vm`, `nrs-vps`) and `sopsedit` come from BBS's `nixos-de/home.nix`. Run the BBS commands from the BBS root.

### 1.1 Publish the server image

From this repo, on a `main` that is green at T2 and with the release workflow pushed to GitHub:

```bash
# version = "0.1.0" in nix/server.nix is the image tag
git tag v0.1.0
git push forgejo main v0.1.0          # [APPROVAL] [CONFIRM] remote names; GitHub gets it as Forgejo's push mirror, or push it there directly
```

The `release` workflow (`.github/workflows/release.yml`, job `server-image`):

1. Checks that the tag matches the image version (`nix eval .#server-image.imageTag`).
2. Runs `checks.server-smoke`.
3. Builds `.#server-image`.
4. Pushes `ghcr.io/idanreed/iwilldo-server:0.1.0` with skopeo. It refuses to overwrite an existing tag.

The run summary prints `…:0.1.0@sha256:…`. The first push creates the GHCR package. **[APPROVAL]** Make it **public** (GitHub → Packages → `iwilldo-server` → Package settings → Change visibility): the services VM and `tests/update-images.sh` pull anonymously. Then check:

```bash
nix run nixpkgs#skopeo -- inspect docker://ghcr.io/idanreed/iwilldo-server:0.1.0 | jq -r .Digest
```

### 1.2 Branch BBS and copy the files

```bash
cd ~/local/projects/server/BasicBastardSelfhosted
git switch main && git pull forgejo main
git switch -c iwilldo
D=~/local/projects/iwilldo/deploy
mkdir -p stacks/iwilldo
cp "$D/compose.yaml" "$D/egress.nix" stacks/iwilldo/
cp "$D/authentik-iwilldo.yaml" headscale-vps/authentik/blueprints/custom/iwilldo-oidc.yaml
```

In `stacks/iwilldo/compose.yaml`, put the digest from 1.1 in the placeholder comment, and remove the `BBS TARGET` header lines from every copied file.

### 1.3 Edit the shared files

Apply each snippet in `deploy/` to the file its `BBS TARGET:` line names, at its `WHERE:` anchor:

- `caddy.iwilldo`: next to Ido's handle in the `*.svc.idanreed.com` site block.
- `authentik-headscale-oidc.yaml`: two hunks (the group, then idan's membership).
- `komodo-sync-stacks.toml`, `gatus.yaml`, `generate-stack-dirs.py` (STACK_NOTES): where `iwilldo` sorts, after `ido`.
- `sqlite_backup`, `generate-stack-dirs.py` (DIR_NOTES), `glance.yml`, `services.md`, `accounts.md` (two rows): after Ido's entries.
- `tests-default.nix.fragment`: the last name in `stackChecks`.

Every anchor is [CONFIRM]: find its neighbours on the day.

### 1.4 Generate, pin, lint and test

```bash
./nixos/generate-stack-dirs.sh && git add nixos/stack-dirs.nix   # d /mnt/fast/iwilldo 0700 1000 1000
./tests/update-images.sh                                         # pins ghcr.io/idanreed/iwilldo-server:0.1.0
./tests/run.sh                                                   # structural lints
./tests/run.sh stack iwilldo                                     # boots the VM with the stack: healthy, loopback only
./tests/run.sh authentik                                         # heavy: the blueprints apply
./tests/run.sh deploy-check
```

### 1.5 Commit, then push the branch for review

```bash
git add -A
git commit -m "feat(iwilldo): IWillDo sync server next to Ido"
git push forgejo iwilldo              # [APPROVAL] the branch only, not main, so nothing deploys
```

### 1.6 VPS first: Authentik

The apps can't sign in until Authentik knows the provider. There is no forward auth, so the Caddy route doesn't depend on it, but deploying the VPS first means the first sign-in works as soon as the route is live.

```bash
nrs-vps                               # [APPROVAL]
curl -s https://auth.idanreed.com/application/o/iwilldo/.well-known/openid-configuration | jq -r .issuer,.jwks_uri
# https://auth.idanreed.com/application/o/iwilldo/
# https://auth.idanreed.com/application/o/iwilldo/jwks/
```

In the Authentik admin UI (the user's own check; agents never touch Authentik admin):

1. **Applications → IWillDo** (slug `iwilldo`, hidden from the library): provider `iwilldo`, public client, both redirect URIs (strict and regex), bound to `iwilldo-users`.
2. **Directory → Groups → `iwilldo-users`**: `idan` is a member.
3. **System → Settings**: "Allow users to change email" and "Allow users to change username" are off ([CONFIRM]).
4. **Customization → Property Mappings**: note what the `email` scope mapping returns for `email_verified` (see [email_verified](#email_verified-and-the-imported-accounts)).
5. **Later, the partner** (PLAN §11.5): Users → their account → Groups → add `iwilldo-users`. This is done once; no blueprint rewrites their groups.

### 1.7 Services VM: switch, then push

```bash
nrs-vm                                # [APPROVAL] lands the /mnt/fast/iwilldo tmpfiles rule; no secret changed
git switch main && git merge --ff-only iwilldo
git push forgejo main                 # [APPROVAL] Komodo's apply registers and deploys iwilldo; caddy, gatus and util pick up their files
```

The switch must come before the push. Without the tmpfiles rule, Docker creates `/mnt/fast/iwilldo` owned by root, and the container (uid 1000, read-only root, no shell, no chown) cannot write to it. If that happens: `nrs-vm`, then Komodo UI → iwilldo → Deploy.

### 1.8 Verify

On the services VM:

```bash
docker ps --filter name=iwilldo                      # Up … (healthy)
docker exec iwilldo iwilldo-server healthcheck && echo ok
sudo ls -ln /mnt/fast/iwilldo                        # iwilldo.db (+ -wal, -shm) owned by 1000 1000; the dir 0700
docker logs iwilldo 2>&1 | head                      # "serving", the server id, no warnings
```

From any device on the tailnet:

```bash
curl -sS https://iwilldo.svc.idanreed.com/api/health                  # {"ok":true}
curl -sS -X POST https://iwilldo.svc.idanreed.com/api/v1/sync          # 401 {"code":"unauthorized",…}
curl -sS https://iwilldo.svc.idanreed.com/                             # {"error":"Not found"} (no web UI)
```

Gatus shows the three `iwilldo` endpoints green; Glance has the link; after the next 02:45 run (or `sudo systemctl start backup-prepare`), `/mnt/fast/_dumps/iwilldo.sqlite` exists.

### 1.9 The clients

`docs/install.md` is the walkthrough for each device. Publishing:

- **Android** **[APPROVAL]**: tag `android-v<versionName>` (see [Android releases](#android-releases)). The workflow attaches the signed APK and its SHA-256 to that GitHub release, and Obtainium follows it.
- **iOS**: `nix run .#ios-build` → `shells/ios/out/IWillDo.ipa`, sideloaded with SideStore. This is SDK-blocked until the Xcode 27.1 SDK is installed (PLAN §11.2). The `.ipa` is not published anywhere; it goes from this machine to the phone.
- **Desktop** **[APPROVAL]** (a BBS `nixos-de` change): the flake's `packages.x86_64-linux.iwilldo` (TUI + CLI) and `iwilldo-desktop`, plus `hm-module.nix` (`programs.iwilldo`, C1's) imported in `nixos-de`, with the repo as a flake input.

### 1.10 First sign-ins

The server starts **empty**, and every user is created at their first authenticated request. A user with no spaces after a sync gets a "Personal" space from their device (deviation sync-3).

1. Idan signs in on one device, then the others. They share his account and its space.
2. The partner is added to `iwilldo-users` (1.6), then idan invites them from any app: Settings → the space's members → **Invite by username** (their Authentik username). The invite binds at their first sign-in, and the space appears on their phone.

### 1.11 Optional: Claude Code on IWillDo during the review

PLAN §4: during the review, IWillDo can be a second MCP server next to Ido. This is a BBS `nixos-de` change, so it needs **[APPROVAL]**:

1. Mint an agent token in IWillDo: Settings → Agent tokens → name it, copy it (it is shown once). The user does this; agents never mint or read live tokens.
2. `sopsedit nixos-de/secrets.sops.yaml`: add `iwilldo/mcp-token` with that value, and declare the secret next to `ido/mcp-token` ([CONFIRM] where).
3. Copy `deploy/claude-code/*` to `nixos-de/modules/home/`, import `iwilldo.nix` **next to** `ido.nix`, and comment out its skill line, so `ido-tasks` stays the task skill. Then `nrs` **[APPROVAL]**.
4. `claude mcp add-json --scope user iwilldo "$(cat deploy/claude-code/mcp-server.json)"`, then `claude mcp list` shows `iwilldo` connected.

A trial import or the migration deletes this token (the import replaces every agent). Afterwards, mint a new one, or use the `ido/mcp-token` value, which the import carries over.

## Trial import (optional, separately approved)

The server starts empty (PLAN §9 M5 step 1). To review with real tasks, import a **copy** of Ido's live data. This is "pulling live data", so it needs its own **[APPROVAL]**. The copy never leaves the services VM. Ido keeps running, and edits made in IWillDo during the review are not kept: step 3 replaces them.

On the services VM, as root (`sudo -i`):

```bash
# 1. A consistent copy of each database while Ido runs (SQLite's backup API; Ido's
#    files are WAL, so a plain cp could catch a half-written state), then
#    rollback-journal mode, because import-wbd refuses a file with a -wal next to it.
src=/mnt/fast/ido                                  # [CONFIRM] Ido's storage dir: db/ and attachments/
dst=/mnt/fast/iwilldo/trial-src
install -d -o 1000 -g 1000 -m 0700 "$dst" "$dst/db"
for f in "$src"/db/*.sqlite; do
  nix shell nixpkgs#sqlite -c sqlite3 "$f" ".backup '$dst/db/$(basename "$f")'"
  nix shell nixpkgs#sqlite -c sqlite3 "$dst/db/$(basename "$f")" 'PRAGMA journal_mode=DELETE;'
done
cp -a "$src/attachments" "$dst/" 2>/dev/null || true
chown -R 1000:1000 "$dst" && chmod -R go-rwx "$dst"

# 2. Import with the server stopped: the container's own image, read-only, no network.
docker stop iwilldo                                # or Komodo UI → iwilldo → Stop
docker run --rm --user 1000:1000 --read-only --network none -v /mnt/fast/iwilldo:/data \
  -e IWILLDO_TZ=America/Chicago "$(docker inspect -f '{{.Config.Image}}' iwilldo)" \
  import-wbd /data/trial-src --archive /data/trial-archive | tee /root/iwilldo-trial-report.md
docker start iwilldo

# 3. The copy holds Ido's plain-text tokens (main-main.sqlite): delete it now.
rm -rf "$dst"
```

Each copy is consistent on its own. Across the files it is only nearly so, because Ido keeps writing between the copies, which is fine for a trial. The final import (step 3) is taken with Ido stopped.

**What the devices do.** The import starts a new dataset. Each device sees the new dataset id at its next sync, writes its unsynced edits to an `iwilldo-unsynced-*.jsonl` file, discards its replica and pulls the imported data (ADR 0002, `docs/sync.md`). The users from the review are replaced by Ido's users. A device keeps its session, and at its next request the server finds its user among the imported ones: by the token's `sub`, or for an imported user without a subject by a verified email (see [email_verified](#email_verified-and-the-imported-accounts)). A token that matches neither gets a new, empty account, which is exactly what step 3's check exists to catch.

**Check** the report against the M4 dry run's: the counts, `N users (M with an OIDC subject)`, converted rules and warnings. Delete `/mnt/fast/iwilldo/trial-archive` when the review ends; step 3 writes the real archive.

## Step 2: the review

PLAN §9 M5 step 2: idan uses IWillDo on the TUI, the GUI and Android, and the partner on the iPhone, next to Ido. Findings go to `docs/review.md`. Each fix round runs the merge gate, then a release ([Releasing a new server version](#releasing-a-new-server-version)), and each redeploy needs its own **[APPROVAL]**. The step ends only with the user's explicit go for the migration.

## Step 3: migrate

One approved step **[APPROVAL]**, after the user's go and after the partner's iOS install (PLAN §7: Ido's web app retires with this step).

**Before starting:**

- The M4 dry run is done, and its report shows every imported user **with an OIDC subject** equal to the one Authentik issues to `iwilldo` (`docs/migration.md` §7 and "Binding at first sign-in"). Otherwise, settle how that user binds first (see [email_verified](#email_verified-and-the-imported-accounts)).
- Both users are in `iwilldo-users`, and every IWillDo device is signed in and synced. Review edits are discarded anyway, and unsynced ones are exported to a file on the device.
- A grace window for Ido is agreed (step 4).

**3.1 A final backup of Ido, then stop it.**

```bash
sudo systemctl start backup-prepare               # [APPROVAL] Ido's nightly dumps, fresh   [CONFIRM] which files cover Ido
# Komodo UI → ido → Stop                           # [APPROVAL] nothing writes to Ido from here on
docker ps -a --filter name=ido                     # Exited (0)
sudo ls -la /mnt/fast/ido/db/                      # a clean stop leaves no -wal files (or empty ones)
sudo tar -C /mnt/fast -czf /mnt/fast/_dumps/ido-final-$(date +%F).tgz ido   # the cold copy rollback falls back on
```

**3.2 Copy Ido's storage to the IWillDo data dir.** Ido is stopped, so a plain copy is consistent:

```bash
sudo install -d -o 1000 -g 1000 -m 0700 /mnt/fast/iwilldo/import-src
sudo cp -a /mnt/fast/ido/db /mnt/fast/ido/attachments /mnt/fast/iwilldo/import-src/
sudo chown -R 1000:1000 /mnt/fast/iwilldo/import-src && sudo chmod -R go-rwx /mnt/fast/iwilldo/import-src
```

**3.3 Import.** This replaces everything IWillDo holds (review data, review users and agents) under a new dataset id:

```bash
docker stop iwilldo
sudo systemctl start backup-prepare                # a dump of the review-period iwilldo.db, for the record
docker run --rm --user 1000:1000 --read-only --network none -v /mnt/fast/iwilldo:/data \
  -e IWILLDO_TZ=America/Chicago "$(docker inspect -f '{{.Config.Image}}' iwilldo)" \
  import-wbd /data/import-src --archive /data/legacy-archive | sudo tee /mnt/fast/iwilldo/import-report.md
docker start iwilldo
```

`--archive` must name an absent or empty directory. If the archive can't be written, nothing is imported. The report is also in `legacy-archive/report.json`.

**3.4 Check the import.**

- **The report**: its counts against the dry run's and against Ido's UI; `N users (N with an OIDC subject)`; every converted rule and warning; the skipped tokens and invites (re-invite by username; mint nothing, because the agent token carries over).
- **T4's comparison**: IWillDo's MCP outputs against the stopped Ido's databases, as the M4 dry run did (`docs/migration.md` §7 step 6), on a copy of `import-src`. [CONFIRM] the exact command once the dry run has settled it; `wbd-diff --round-trip` takes recorded reads, not a live dump. Running it off the VM means pulling the copy, which is part of this step's approval.
- **The legacy archive** (`/mnt/fast/iwilldo/legacy-archive/`, PLAN step 3.5): `README.md`, notes per project, comments per task, `attachments/index.csv` with every `file_status` `ok`, mindmaps, `times.csv`.
- **The devices**: each one has dropped its review data and pulled the import, and each user sees their spaces, members and colours. The partner's iPhone too.

**3.5 Remove the raw copy.** `import-src` holds Ido's plain-text tokens (`main-main.sqlite`). Ido's own directory stays as the rollback source:

```bash
sudo rm -rf /mnt/fast/iwilldo/import-src
```

**3.6 Switch Claude Code in BBS** **[APPROVAL]** (PLAN §4, step 3.4). The imported agent token keeps working (it is stored hashed), so the sops value only moves keys:

1. `sopsedit nixos-de/secrets.sops.yaml`: set `iwilldo/mcp-token` to the value of `ido/mcp-token`. **Keep `ido/mcp-token` until step 4**, so the rollback can go back. The user does this; no agent reads the value.
2. In `nixos-de/modules/home/`: replace `ido.nix` (and its `ido-api`, `ido-mcp-headers`, `ido-tasks`) with `deploy/claude-code/`'s `iwilldo.nix`, `iwilldo-api`, `iwilldo-mcp-headers` and `iwilldo-tasks/SKILL.md`, skill line included. If `iwilldo.nix` came in during the review (1.11), uncomment its skill line and drop `ido.nix`.
3. `nrs` **[APPROVAL]**, then `claude mcp remove --scope user ido` and, unless already done in 1.11, `claude mcp add-json --scope user iwilldo "$(cat …/mcp-server.json)"` ([CONFIRM] the scope `ido` was added with).
4. Check: `claude mcp list` shows `iwilldo` connected and no `ido`; `iwilldo-mcp-headers` prints a bearer; a `list_projects` call answers the imported tree; `iwilldo-api GET /spaces` lists the space.

**3.7 Commit** the BBS change (`nixos-de` and nothing in `stacks/ido`) and push **[APPROVAL]**.

## Step 4: retire Ido

Approved separately **[APPROVAL]**, after the grace period the user chose (PLAN §9 M5 step 4). Until then, [rollback](#rollback) can restart Ido as it was.

1. **BBS**, on a branch, then pushed:
   - Remove `stacks/ido` and its `[[stack]]` block in `komodo/sync/stacks.toml` (delete mode makes `apply` run `compose down`).
   - Remove Ido's Caddy handle, Gatus endpoints, Glance link, `sqlite_backup` line(s), stack-dir notes, `tests/default.nix` entry, and its `docs/services.md` and `docs/accounts.md` rows.
   - **Authentik:** removing a blueprint file does not delete what it created. First set `state: absent` on every entry of `ido-oidc.yaml` (provider, application, bindings) and `nrs-vps` once; then delete the file (PLAN: "a removal-only blueprint").
   - `nixos-de`: drop `ido/mcp-token` from `secrets.sops.yaml` and its declaration.
   - Order: `nrs-vps`, `nrs-vm`, `git push forgejo main`.
2. **Ido's data**: make `/mnt/fast/ido` read-only (`sudo chmod -R a-w /mnt/fast/ido`), keep it, and its cold copy in `_dumps`, for 30 days, then delete them **[APPROVAL]**.
3. **The fork**: archive `IdanReed/Ido` on GitHub **[APPROVAL]**.

## Rollback

**Before step 3: IWillDo alone.** Ido never depended on it.
- Stop it: Komodo UI → iwilldo → Stop (the next push that touches the stack starts it again).
- Remove it: set `state: absent` on the `iwilldo-oidc.yaml` entries (provider, application, binding) and on the `iwilldo-users` group hunk, then `nrs-vps`. Then `git revert` the BBS commit, then `nrs-vm` and `git push forgejo main`. `/mnt/fast/iwilldo` stays on disk and in the backups until it is deleted by hand.

**After step 3, until step 4: back to Ido.** Ido's files were only copied, never written, so starting `stacks/ido` restores Ido exactly as it was at step 3 (PLAN §9 "Rollback"):

1. Komodo UI → ido → Deploy/Start **[APPROVAL]**.
2. Revert the `nixos-de` switch (3.6): `ido.nix` back, `nrs`, `claude mcp add-json` for `ido` (the command is in `ido.nix`), `claude mcp remove iwilldo`. `ido/mcp-token` was kept.
3. What was entered in IWillDo after the migration is not in Ido. It is in `iwilldo.db`: list it from IWillDo's apps or MCP and re-enter it in Ido by hand.
4. Stop `stacks/iwilldo`, or leave it running unused.

**A bad IWillDo release.** Put the previous tag back in `stacks/iwilldo/compose.yaml` and the `docs/services.md` row, run `./tests/update-images.sh` and `./tests/run.sh`, then commit and push **[APPROVAL]**. If the bad release migrated the schema, the old binary refuses the file and exits, so restore the pre-upgrade copy:

```bash
docker stop iwilldo
sudo cp /mnt/fast/_dumps/iwilldo-pre-<version>.sqlite /mnt/fast/iwilldo/iwilldo.db
sudo rm -f /mnt/fast/iwilldo/iwilldo.db-wal /mnt/fast/iwilldo/iwilldo.db-shm
sudo chown 1000:1000 /mnt/fast/iwilldo/iwilldo.db && sudo chmod 600 /mnt/fast/iwilldo/iwilldo.db
docker run --rm --user 1000:1000 --read-only --network none -v /mnt/fast/iwilldo:/data \
  "$(docker inspect -f '{{.Config.Image}}' iwilldo)" rotate-server-id
docker start iwilldo
```

Run `rotate-server-id` with the container's own image, which is the rolled-back release. A newer binary would migrate the restored file forward, and the old one would then refuse it. Restoring the nightly `/mnt/fast/_dumps/iwilldo.sqlite` works the same way.

**What a restore costs.** Each device sees a new server id at its next sync and then keeps what it has, resets its cursors, re-sends its whole state and pulls everything back (Idid ADR 0004 Amendment 1, `docs/sync.md`). The server also rotates by itself when it starts on a copy taken from a running server, which is true of the nightly dump and the pre-upgrade copy, because the file still carries the serving mark. Only a change synced after the copy by a device that has since lost its replica is gone for good. **Never** restore across an `import-wbd`: a copy from before the migration holds the review dataset, and every device would discard its replica again.

## Releasing a new server version

1. Bump `version` in `nix/server.nix` (the image tag), merge, and wait for T2 green on `main`. Then tag `v<version>` and push the tag **[APPROVAL]** (1.1).
2. Take a pre-upgrade copy of the database, because migrations are forward-only:

   ```bash
   sudo systemctl start backup-prepare      # a fresh /mnt/fast/_dumps/iwilldo.sqlite
   sudo cp /mnt/fast/_dumps/iwilldo.sqlite /mnt/fast/_dumps/iwilldo-pre-<version>.sqlite
   ```

3. In BBS: update the tag in `stacks/iwilldo/compose.yaml` and the `docs/services.md` row, run `./tests/update-images.sh`, `./tests/run.sh` and `./tests/run.sh stack iwilldo`, then commit and `git push forgejo main` **[APPROVAL]**.

## Android releases

The `android-apk` job of `release.yml` runs on an `android-v<versionName>` tag:

1. Checks the tag against `versionName` in `shells/android/app/build.gradle.kts`, and that no such release exists.
2. Writes the signing key from the `android-release` environment's secrets to a 0600 properties file in the runner's temp dir. The secrets are `ANDROID_RELEASE_KEYSTORE_B64` (the PKCS12 keystore, base64), `ANDROID_RELEASE_STORE_PASSWORD`, `ANDROID_RELEASE_KEY_ALIAS` and `ANDROID_RELEASE_KEY_PASSWORD`.
3. Runs `nix run .#android-release` with `IWILLDO_RELEASE_PROPERTIES` pointing at that file.
4. Attaches `iwilldo-<version>.apk` and `iwilldo-<version>.sha256` to the GitHub release `android-v<version>`.

The bare `v<version>` tags are the server's, so the Android tags carry the prefix, and Obtainium follows the releases (`docs/install.md`).

To release: bump both `versionName` and `versionCode` (Android refuses an update with a lower `versionCode`), merge, wait for T2 and T3, then tag and push **[APPROVAL]**.

**Not ready yet** (see [Known gaps](#known-gaps)): IWillDo has no `android-release` app and no release signing in Gradle. Idid has both (its `nix/android.nix` `android-release`, and `app/build.gradle.kts`'s `checkReleaseSigning`). Until they are ported, the job stops at "Release build is available" with an error, before it touches the secrets.

**The key** [CONFIRM]:
- Either a new keystore for IWillDo (`keytool -genkeypair -keystore iwilldo-release.jks -storetype PKCS12 -keyalg RSA -keysize 4096 -validity 11000 -alias iwilldo`), or Idid's (`~/.config/habits-clone/release.jks`, alias `tandem`). One key per app limits the damage of a leak.
- Either way, the keystore is uploaded as an environment secret **[APPROVAL]** (GitHub → Settings → Environments → `android-release`, with a deployment tag rule `android-v*`). That puts a copy of the key on GitHub. Idid's precedent is the other way: it signs locally and attaches the APK by hand.
- Back the keystore up outside this machine. If it is lost, users must uninstall to update. Pin its certificate's SHA-256 in `android-release`, as Idid does, and in `docs/install.md`.

## First-login safety

There is no first-login owner: the server has no admin and no setup step. **Who can sign in is the whole access decision**, made in three places:

1. **Reaching the server.** Caddy listens on the tailnet only. The container publishes on `127.0.0.1` only, so nothing reaches it except through Caddy ([CONFIRM] the Headscale policy lets invited users reach the services VM's `:443`, as for Idid).
2. **Getting a token.** The `iwilldo` application is bound to `iwilldo-users`, and Authentik checks that binding at the authorize step. The server accepts only access tokens signed by this provider's key (RS256, against its JWKS), with exactly this `iss`, an `aud` containing `iwilldo`, `azp` = `iwilldo` and a `scope` claim. A token from any other Authentik application, and Authentik's ID token, fail.
3. **Seeing data.** A user sees only the spaces they are a member of: every route checks membership, and an unknown space answers like a foreign one (`docs/reviews/m4-security.md`, "Checked and found sound").

**Removing someone.** Taking a user out of `iwilldo-users` stops new sign-ins. It does **not** stop a device that already holds a refresh token, because Authentik's refresh grant does not re-check the binding. To cut access at once, also deactivate the user in Authentik, which deletes their tokens. **Agent tokens are the server's own** and outlive both: list them with `docker exec iwilldo iwilldo-server agent list --user <id>` (the user id is `GET /api/v1/me`'s `profile.user`) and revoke each with `docker exec iwilldo iwilldo-server agent revoke <agent-id>`. The image has no shell, but `docker exec` runs the binary directly, as the healthcheck does. To take them out of a shared space, the space's owner removes them in Settings.

**Rebuilding Authentik.** A rebuilt Authentik database issues new `sub`s (`hashed_user_id` hashes the user's database id with the install's id). The next sign-in then creates a new, empty user, and the old rows stay behind. Re-key them by hand before the devices sync, with the server stopped and a backup taken: `UPDATE users SET sub = '<new sub>' WHERE id = '<old id>';`. The new `sub` is the user's `uid` in Authentik's API. Then run `rotate-server-id`. `docs/migration.md` ("Binding at first sign-in") has the full procedure, including how to delete an empty account that was already created.

## email_verified and the imported accounts

The server binds an imported Ido user in one of two ways (`docs/migration.md` "Binding at first sign-in", M1 review #7):

- **by subject**: the fork's `googleSubject` is imported as the user's `sub`, and the first token with that `sub` is that user;
- **by verified email**, only for an imported user without a subject: the first token whose `email` matches **and** whose `email_verified` is `true`. A matching but unverified email is refused with 403 rather than given a second, empty account.

What Authentik puts in `email_verified` depends on the `email` scope mapping. In the public source, the default mapping returns `"email_verified": True` through 2025.8 and `"email_verified": False` from 2025.10 on (2026.8.5 returns `False`; `blueprints/system/providers-oauth2.yaml`). The blueprint uses the instance's `email` mapping, as Idid's does, and BBS's chain applies an "email-verified" blueprint first, which may replace the default. [CONFIRM] which one the instance uses. What each answer means:

| The dry run shows | The mapping returns | Then |
|---|---|---|
| every imported user has a subject, equal to Authentik's for `iwilldo` | anything | They bind by subject. `email_verified` doesn't matter. This is the expected case: Ido signs in through the same Authentik, and `hashed_user_id` is the same for every provider with that mode ([CONFIRM] Ido's provider uses it). |
| a user without a subject | `True` for everyone | They bind by email at their first sign-in. This is safe only if users can't change their own email (1.6 item 3): otherwise anyone in `iwilldo-users` could set that address and take the account. Have both users sign in right after `import-wbd` (security review, "Deployment checks"). |
| a user without a subject | `False` | Their sign-in is refused (403). Bind them by hand before step 3 ends, with the server stopped: set the imported row's `sub` to their Authentik `uid` (`docs/migration.md`), then run `rotate-server-id`. Or give `iwilldo` an `email` mapping that returns `True` for this one sign-in. |
| a subject that differs from Authentik's | — | A new, empty account at first sign-in. Re-key it by hand (`docs/migration.md`, the procedure in four steps). |

## How the drafts were checked

All checks ran locally, without BBS, Authentik, Komodo or any live host (scripts in the session scratchpad):

- **Compose.** `docker compose -f deploy/compose.yaml config` parses. The file ran with an override that changed only the data dir, the network (host, so that the container could reach a local dev-oidc), the listen address and the issuer, using the image `nix build .#server-image` produced (loaded locally, never pushed). With that:
  - it came up healthy, as uid 1000, with a read-only root, `cap_drop: ALL`, `no-new-privileges`, the memory limit and SIGTERM;
  - `docker exec … iwilldo-server healthcheck` exits 0;
  - the admin CLI works next to the running server, both as `docker compose run --rm iwilldo agent list --user …` and as `docker exec <container> iwilldo-server agent list --user …` (the latter listed the imported fixture's live and revoked agents);
  - a clean stop took under a second, and after a start the server id was unchanged;
  - the runbook's `import-wbd` command (`docker run` with the container's image, `--read-only --network none`) imported `fixtures/wbd/m1-shared` and wrote the archive, and the server came back healthy.
- **Caddy.** The snippet, inside a BBS-shaped `*.svc.idanreed.com` site block (`tls internal`, loopback, high ports), passes `caddy validate` in BBS's own image, `ghcr.io/idanreed/caddy-cloudflare:2.11.9-cf0.2.4`. Running in that image:
  - in front of an echo upstream, forged `X-Authentik-*`, `Forwarded` and `X-Real-IP` headers never arrive, and `X-Forwarded-For` is Caddy's own;
  - the body limits answer 413 at 1 MiB + 1 (MCP and REST, chunked too) and at 16 MiB + 1 (sync), and pass at exactly 1 MiB and 16 MiB;
  - a client that stalls mid-body on `/api/mcp` doesn't reach the upstream until the body is complete (`request_buffers`), while `/api/v1/sync` is streamed;
  - in front of the container, 20 of 20 checks passed: the Gatus probes' conditions (`/api/health` `{"ok":true}`, anonymous sync 401 `unauthorized`), anonymous MCP 401, `/` the fork's 404, a space created and synced through Caddy, an agent token refused on sync, the event stream's heads on connect and **a hint 17 ms after an MCP write**, `create_tasks` and `tools/list` (16 tools) with an agent token.
  - Caddy 2.11.9 has no per-route body read timeout (`request_body { read_timeout }` is refused), hence the buffering. Its defaults cover the other two timeouts of review #3: a connection whose headers never finish was closed after 60.1 s, and an idle keep-alive after 300.0 s.
- **Authentik blueprint.** Every model and attribute name, enum value and redirect-URI key of `authentik-iwilldo.yaml` checks against Authentik's published blueprint schema at 2026.8.5. The regex accepts `http://127.0.0.1:<1–5 digits>/callback`, and refuses `localhost`, https, other hosts (`127.0.0.1.evil.com`), extra path, a query and a trailing newline, under `re.fullmatch` as `authorize.py` applies it. The token rules, `sub_mode`, the tenant defaults and the `email` mapping history were read from the same public source. It was not applied to any Authentik.
- **The Claude Code drafts.** `iwilldo.nix` builds with nixpkgs (`writeShellApplication`, so both scripts pass shellcheck). Against the container: `iwilldo-mcp-headers` printed the bearer, and `iwilldo-api` listed the space, resolved `{space}`, read a day's items and moved a task with `placement`.
- **The workflow.** `actionlint` (with shellcheck) and `yamllint` are clean. `nix eval .#server-image.imageTag` is `0.1.0`. The workflow has never run.
- **Nix.** `deploy/egress.nix` and `deploy/claude-code/iwilldo.nix` pass nixfmt, statix and deadnix (T1 checks every `.nix` file in the repo).

## Known gaps

- **Android release build** (not D1's paths): `nix/android.nix` needs an `android-release` app and `shells/android/app/build.gradle.kts` release signing from `IWILLDO_RELEASE_PROPERTIES`, both ported from Idid with the certificate pinned. Until then the `android-apk` job stops early.
- **CI build cost**: `nix/rust.nix` builds every workspace dependency (gpui's included) for the server image, on a GitHub runner with no binary cache. A server-only dependency build in `nix/server.nix`, or a cache, would cut it.
- **F3** (the security fixes) is not merged: no server-side timeouts, rate limits or 0600 files yet. The drafts cover what they can in the meantime: Caddy's body limits and buffering, a loopback-only publish, the 0700 data dir and a memory limit. Uncomment the F3 lines in compose when it lands.
- **`hm-module.nix`** is C1's and not merged yet; `docs/install.md` describes it from C1's brief.
- **Live T4 comparison**: `wbd-diff --round-trip` replays recorded reads; comparing a real dump is the M4 dry run's procedure, still to be written.
- **iOS** is SDK-blocked: no `.ipa` until the Xcode 27.1 SDK is installed.
