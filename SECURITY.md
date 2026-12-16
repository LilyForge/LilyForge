# Security policy

## Reporting a vulnerability

Report it privately: open this repository's **Security** tab and choose **Report a vulnerability**.
Only the maintainers can read the report. Please do not open a public issue for it.

A useful report says:

- what an attacker can do, and what they need first (a score the user opens, a project they trust, a
  network position, a local account);
- the version (`lilyforge --version`, or **Help → Export Diagnostic Report…** in the desktop application)
  and the operating system;
- the steps that show it, with the smallest `.ly` file or project that does. Do not attach a score
  you are not free to share;
- what you expected instead.

The project is maintained in spare time and promises no response time. A report is acknowledged,
checked and, if confirmed, fixed in a new release; the advisory published with the release credits
you unless you ask otherwise.

## Supported versions

Only the latest release, and the latest beta when there is one, receive security fixes.

## What to expect from LilyForge

- **A LilyPond score is a program.** LilyPond runs the Scheme inside it. LilyForge asks before it
  compiles a project you have not trusted, and runs LilyPond as a separate, time-limited process, but
  a trusted score can do whatever you can do on your computer. [docs/SECURITY-BUILD.md](docs/SECURITY-BUILD.md)
  describes exactly what is and is not contained.
- **Updates are verified.** The updater installs only a package signed with LilyForge's key. The
  packages are not signed with an Apple or Microsoft certificate;
  [docs/INSTALLATION.md](docs/INSTALLATION.md) explains how to verify a download.
- **Nothing is sent anywhere on its own.** [docs/PRIVACY.md](docs/PRIVACY.md) lists what is stored and
  the one request the application can make.

A score that does something harmful after you have trusted its project is not a vulnerability by
itself. Running one without asking, or letting one escape a limit that document states, is.

Vulnerabilities in GNU LilyPond itself belong to
[its own project](https://lilypond.org/bug-reports.html).
