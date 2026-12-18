# Quark release mirror

The GitHub-hosted workflow runs on main after a successful tag push through Release HongHUD-D4. It can also be dispatched on main for an existing stable tag. A PR only runs tests and a pinned CLI installation without account access.

## Initial setup

Create a dedicated GitHub environment named quark-release restricted to the main branch (no tags). Only grant access after reviewing all workflows with access to this environment. Prefer a dedicated distribution account. The official CLI uses OAuth authorization and can access other data in that account. The login code is not a permanent API key.

Store a random 32-byte key as base64 in environment secret QUARK_STATE_KEY. Use seal() in scripts/quark-state.cjs with that key to encrypt the single-account Codex CLI configuration. Store the base64 ciphertext in environment secret QUARK_BOOTSTRAP. Set environment variable QUARK_STATE_ID to a new random identifier on each authorization. Never commit CLI state, log it, or pass its contents as command-line arguments.

After setup, dispatch Publish Quark mirror on main for the existing release. Confirm it reports the original share and both file sizes. Test a second run to verify encrypted state recovery. Cross-machine OAuth acceptance depends on Quark. If login expires or the provider rejects the runner, reauthorize and rotate both secrets and the state ID.

## Operation

- Only signed stable releases are eligible. Both the ZIP and checksum must match the updater manifest. The workflow does not execute the package.
- Uploads target the existing HongHUD folder only. A name/size conflict stops the job. Retries skip existing matching files and recheck the share. No cleanup of older releases is performed.
- Runner credentials are temporary. A refreshed CLI configuration is sealed with AES-256-GCM before being saved as an Actions artifact. Artifacts may be downloaded by readers of this public repository. Only ciphertext is retained, for up to 90 days. Never publish the encryption key. If there is no retained artifact, the original encrypted authorization is tried.
- The CLI archive is pinned by version and SHA-256. Recheck the official package and tests before updating that pin. Keep the manifest public key in sync with the release signer.
- A failed mirror does not invalidate the GitHub release. Inspect the workflow failure and rerun with the same tag. A green job confirms names and sizes on the public share, not a full remote re-download.
