# BBS TARGET: nixos/generate-stack-dirs.py
#
# Two hunks (Idid's shape). Then run ./nixos/generate-stack-dirs.sh and
# `git add nixos/stack-dirs.nix`: it adds the tmpfiles rule for
# /mnt/fast/iwilldo, which nrs-vm lands before the first deploy (docker would
# otherwise create the bind source root-owned and the container could not
# write).
#
# Mode 0700 (docs/reviews/m4-security.md #6): the directory holds every
# user's tasks and emails, and after the migration Ido's notes, comments and
# attachments (the legacy archive). Only uid 1000 (the container) and root
# (backups) need it. [CONFIRM] the generator takes a "mode" key; Idid's entry
# had only "owner" and produced `d /mnt/fast/idid 0755 1000 1000 -`. If it
# doesn't, add one, or chmod once by hand and note it in STACK_NOTES.

# ---------------------------------------------------------------------------
# HUNK 1 — WHERE: STACK_NOTES, where "iwilldo" sorts (after "ido").
# [CONFIRM] the neighbours on the day.
# ---------------------------------------------------------------------------

    "iwilldo": """\
1000:1000 and 0700, and the image cannot heal a wrong owner: it runs as
`user: 1000:1000` with a read-only root, no shell, no root entrypoint and
no chown, so the first write to a root-owned /data exits the container. One
directory holds iwilldo.db (SQLite, WAL), the whole state, dumped by
backup-prepare.sh, and after the migration legacy-archive/ (files).""",

# ---------------------------------------------------------------------------
# HUNK 2 — WHERE: DIR_NOTES, after Ido's entry (or Idid's), before
# "# --- app uids".
# ---------------------------------------------------------------------------

    # --- iwilldo -----------------------------------------------------
    "/mnt/fast/iwilldo": {"owner": ("1000", "1000"), "mode": "0700"},
