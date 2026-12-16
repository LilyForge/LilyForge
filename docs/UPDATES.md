# Updates

> **Purpose**: how LilyForge finds, verifies and installs a newer version, and how to go back.
> **Audience**: users, and the maintainer publishing an update.

## When LilyForge looks

Never on its own. A check runs only when you choose **Help → Check for Updates…**, or at each start
if you turn on **Check at startup** under Settings → Updates (off by default). Without either,
LilyForge makes no network request at all, and it works fully offline whether or not you ever
update.

## Channels

| Channel | What it offers |
|---|---|
| Stable (default) | Published releases only |
| Beta | Betas and release candidates as well |

The channel is chosen under Settings → Updates. The stable channel reads the manifest of the latest
published release on GitHub; the beta channel reads the one attached to the `updater-beta`
pre-release.

## What happens when you install

1. The check shows the version on offer, the version you have, the channel, the publication date and
   the release notes. Nothing is downloaded yet.
2. **Install** downloads the package. The download can be cancelled; nothing is installed until it
   completes.
3. The package is checked against LilyForge's signing key. A package that does not verify is
   refused with an error and never installed.
4. The new version is installed in place of the old one. Your projects, settings, sessions,
   recovery entries and snippets live outside the application and are left as they are.
5. Quit and reopen LilyForge to use the new version. Quitting goes through the normal shutdown, which
   saves open work first. On Windows the installer closes LilyForge itself.

If any step fails, the installed version is unchanged and keeps working. Run the check again to
retry.

## Installing by hand

Every release also carries the full packages. You can download one, verify it against `SHA256SUMS`
as described in [INSTALLATION.md](INSTALLATION.md), and install it over the current version; this is
also how to update a computer that is never online.

## Going back to an earlier version

The updater only ever offers newer versions. To go back, uninstall LilyForge as described in
[UNINSTALL.md](UNINSTALL.md), keeping your data, and install the earlier package from its release
page. A newer version may have written settings or project metadata that an older one does not
understand; such a key is reported as unknown rather than silently dropped. Switching from the beta
channel to stable does not downgrade: you keep the beta until a stable release newer than it
appears.

## For the maintainer

Publishing an update is part of the release procedure in [RELEASING.md](RELEASING.md). An update
needs the build to be made with the updater signing key, and the `latest.json` manifest generated
from all three platforms' builds.
