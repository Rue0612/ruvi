# 0058. Ruvi installs the newest program that a sidecar needs, if its maker signed it

Accepted, 2026-12-26. Adds to [0025](./0025-plugin-sidecars.md). For a maker that doesn't sign, see [0084](./0084-a-program-its-maker-does-not-sign-is-pinned.md).

**Decision:**
- A sidecar can declare a `[program]` in `ruvi-sidecar.toml`: where its maker publishes it, the maker's public key and that key's fingerprint.
- `ruvi --sync` and a plugin's update install the newest version, straight from the maker and unchanged.
- The maker's signature of the list of files is checked with `gpgv`, then the file's SHA-256 against that list. Without `gpgv`, or when a check fails, nothing is installed and the installed version stays.
- Ruvi never goes back to an older version, and `packages.lock` doesn't hold one.
- `download = false` in the sidecar's table leaves the program to the user.

**Why:** an AI company's tool changes every few days, and an old one can stop working with its service. The signature says who made it without a version that we tested.

**Rejected:**
- A version and hash pinned in the driver: safer, but each new version waits for a new driver.
- Only the checksum: it comes from the same site as the file, so it proves nothing about who made it.
- An OpenPGP crate: a large dependency for something GnuPG does.
- Running the maker's install script: it writes to the user's home and updates by itself.
