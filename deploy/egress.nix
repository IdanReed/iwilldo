# BBS TARGET: stacks/iwilldo/egress.nix (whole file). Outbound policy for the
# iwilldo stack (nixos/modules/egress.nix), the shape of stacks/idid's.
#
# The server's one outbound call is Authentik's JWKS (the token signing keys):
# fetched lazily on the first authenticated request, after
# IWILLDO_JWKS_TTL_SECS, and on a token with an unknown `kid`. compose.yaml
# pins auth.idanreed.com to the VPS's tailnet IP, so that IP is the whole
# allow-list. Nothing else leaves: no update check, no telemetry, no push
# service (live updates are server-sent events to the apps).
# [CONFIRM] the VPS's tailnet IP (100.64.0.1, as compose.yaml's extra_hosts).
{
  mode = "deny";
  allow = [
    {
      to = "100.64.0.1/32";
      port = 443;
      why = "Authentik JWKS for verifying the apps' bearer tokens (auth.idanreed.com, pinned to the VPS's tailnet IP by extra_hosts)";
    }
  ];
}
