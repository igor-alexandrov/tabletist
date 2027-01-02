# Database passwords from 1Password

## Scope and trust

A person can link a PostgreSQL or MySQL family connection to a field,
or start a new draft from a Database item. No sync, startup discovery,
master password, external helper daemon, AI keys or SSH changes.
Use optional CLI v2. The [SDKs](https://www.1password.dev/sdks) support
desktop authorization and item operations in Go, JavaScript and Python.
The CLI avoids shipping another language runtime or FFI and supports
[desktop authorization](https://www.1password.dev/cli/app-integration)
on macOS, Windows and Linux. Authorization can outlive a single read.

## Persistence and access

Extend PasswordMode with a distinct database-only mode. Store a validated
password_reference and password_account (account UUID) beside it.
Require explicit account selection even for a pasted reference, offering
the sole account when discovered. Preserve older file versions where
possible. Reject mixed sources, invalid modes for SSH or other engines,
missing parts and unsupported versions. Include both values in the
approval target via a digest. No change to existing command configurations.

Only interactive desktop operations may invoke the provider. Exclude these
connections from program discovery and opening, including indirect Files
attachments, proposals, MCP, CLI and service. Enforce again at open.
No standalone changes. Never let an auth failure downgrade to Ask.
Do not launch op during automatic restore. Resolve afresh at backend
session creation, including Test, reconnect and idle reopen. Keep the
result out of workspace state, keyring, diagnostics and replies.

## Process boundary

Use a trusted absolute installation path, never the working directory
or a shell. Use separate arguments, null stdin, no CLI cache, discard
stderr, remove inherited OP_* overrides including sessions, Connect and
service tokens. No signin. Limit duration (30 seconds), stdout (64 KiB
for secrets, 4 MiB for JSON), kill and reap on cancellation or overflow.
Use [read](https://www.1password.dev/cli/reference/commands/read)
with --no-newline and explicit --account. Preserve whitespace. Accept
only [references](https://www.1password.dev/cli/secret-reference-syntax)
with vault, item, optional section and field, no query, control characters
or empty components. Prefer IDs. Map failures to localized remedies,
group ambiguous denials and missing objects without quoting output.

## Interaction

Both sheet and terminal forms share source choices, validation and
actions. Clear stale typed secrets and invalidate pending work on changes.
Test access returns status alone. Browse on request only. Give each
request an identity, cancel on dismissal and ignore late replies.
Use existing keyboard, focus and accessible controls across all looks.

Run account list, vault list, item list scoped by vault, then item get
only after explicit selection, all JSON. Filter locally. Project only
IDs and display labels. Selected item JSON can contain plaintext.
Do not retain values of concealed fields. Build field references from
validated IDs under the selected account and vault. Confirm before use.

New connection offers From 1Password. Restrict to DATABASE items.
The [official template](https://www.1password.dev/cli/item-template-json)
uses database_type (MENU), hostname, port, database and username
(STRING), password (CONCEALED). Match IDs and types, ignore custom
metadata, reject ambiguous or unsupported engines and unsafe endpoints.
Allow incomplete drafts and duplicate names for review with distinct
identity. Apply normal safe defaults, no imported executable options,
trust decisions or grants. Never save or connect on import.

## Verification and follow-up

Use synthetic Bookshop fixtures only. Verify real desktop prompts,
packaged executable discovery and item variants manually with consent.
Future work could add other Database categories after schema review.
