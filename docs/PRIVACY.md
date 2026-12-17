# Privacy

> **Purpose**: state how LilyForge handles local source and diagnostic data.
> **Audience**: users, maintainers and reviewers.

LilyForge is local-first and offline-capable. It has no telemetry, account, cloud recovery or
automatic crash/source upload.

## Recovery data

Unsaved source snapshots remain in the platform application-data directory. They are never placed
inside a project unless the user explicitly exports a copy. Ordinary logs use opaque recovery ids,
schema versions, generations and lifecycle states; they do not contain recovery text. Structured
desktop reports omit source and redact user content by design.

Recovery entries contain project paths because explicit restoration needs identity. Treat the
application-data directory as sensitive user data. Discard removes only the selected entry;
application-state reset must list its exact local targets and must never include project files.


## Trusted projects

The folder paths of the projects you marked as trusted are kept in `trusted-projects.json` in the
application-data directory. They are not sent anywhere.

## Diagnostic report

**Help → Export Diagnostic Report…** builds a report on this computer and shows it in full before
anything else happens. It is copied or saved only when the user presses Copy or Save, and saved
only where the user chooses in a native dialog. It is never uploaded.

It contains the build identity, the operating system, architecture and webview version, the
LilyPond installations found, the **names** of settings that were changed and the layer that
changed them (never their values), the recovery state as counts, and the recent failures and
warnings this session raised. It never contains score source or recovered text.

Paths are shortened to their last component unless the user ticks **Include full paths** after
seeing the preview. The home folder's own name, which is usually the user's, is left out. A folder
that is mentioned without a path, such as a project's name inside a message, is not recognised: read
the preview before sharing it. **Help → Copy System Information** copies only the build, platform
and LilyPond version lines.

## Update checks

LilyForge contacts the network for updates only when the user runs **Help → Check for Updates…**
or turns on **Check at startup** in Settings → Updates, which is off by default. The request reads
a public release manifest from GitHub and sends nothing about the user beyond what any HTTPS request
carries.
