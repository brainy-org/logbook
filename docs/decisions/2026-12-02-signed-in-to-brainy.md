# Signed in to brainy, not a pasted token

**Verdict.** The desktop app signs in to brainy in the browser: "Sign in
with brainy" in Settings opens brainy's consent page, the person allows
logbook to write pages, and the browser comes back to a loopback port the
app listens on. The app keeps the grant (OAuth 2.1, PKCE S256, for
brainy's REST API: the resource `<brainy>/api/v1`) in `secrets.json`, in
place of a personal token, and renews it as it goes
(`crates/client/src/signin.rs`; brainy's side:
brainy's `docs/decisions/2026-12-02-oauth-grants-for-the-rest-api.md`).
The CLI keeps `BRAINY_TOKEN`; the Android app keeps the pasted token. A
personal token set before still works on the desktop until the person
signs in, which replaces it.

## Why

A personal token meant opening brainy's Settings → Connections, making a
token with the write scope, copying it and pasting it into logbook: a
step people got wrong (a read token, a token from another brainy), with a
secret that never expires passing through the clipboard. A sign-in is a
button and a consent page; the grant it gives lasts an hour, its refresh
token is spent on every use, and brainy lists and revokes it like a
token.

## How it works

- **Discovery, then registration**: `SignIn::start` reads
  `/.well-known/oauth-protected-resource/api/v1` (the resource and its
  authorization server), then the server's metadata, binds `127.0.0.1:0`
  and registers the app with that port's `/callback` as its only
  redirect URI. A sign-in is a new client: brainy matches redirect URIs
  exactly, and the port is new each time. The earlier grant is ended in
  brainy (revoked) when the new one is kept.
- **The code comes back to the app only**: the loopback port answers one
  request with the right `state`; anything else (a favicon, a stray tab)
  is answered and ignored. The app waits up to 15 minutes, or until
  Cancel; dropping the wait closes the port.
- **One `Keeper` per grant in the process** (`settings.rs`, `KEEPER`):
  every page written, Ask and every pending meeting finished ask it for
  the access token. It renews the token 2 minutes before it expires, and
  once on a 401 (unless another request already did), one renewal at a
  time under its lock: a refresh token works once, so two renewals with
  the same one end the grant. Each renewal is written to `secrets.json`
  before the process can lose it.
- **A keeper of an earlier sign-in never writes**: each sign-in or
  sign-out starts a generation, and a keeper still held by a meeting
  being finished keeps its renewals to itself, so it cannot put an old
  grant over the new one.
- **The grant is for one brainy**: it records the address it was signed
  in to (`base_url`), and is used only while the settings name that one.
  Changing the address asks for a new sign-in.
- **A grant brainy ended is a token refused**: a renewal refused
  (`invalid_grant`: revoked in brainy, unused for 90 days, a password
  changed) is an `HttpStatus` 401, so a pending meeting waits for a new
  sign-in like it waited for a new token (`finishing.rs`), and the app
  says "Sign in to brainy again".

## Rejected

- **A sign-in that mints a personal token**: a flow of brainy's own
  beside the standard one, and a credential that never expires on a
  laptop.
- **Writing through brainy's MCP endpoint, whose grants existed
  already**: the same operations over JSON-RPC, a rewrite of `brainy.rs`
  and Ask for nothing the REST API lacks.
- **Signing in from the CLI and the Android app now**: the CLI's people
  are those who make tokens; on Android the browser takes the screen and
  the app may be stopped before the code comes back, which wants an app
  link instead of a loopback port. Both can use `signin.rs` later.
- **A refresh token kept in the keychain**: the app moved its secrets
  out of the keychain (`2026-10-27-desktop-app.md`), and the grant is
  written at every renewal, where the keychain would ask again.
