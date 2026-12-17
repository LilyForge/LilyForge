# Support

> **Purpose**: where to ask and report, what to send and what not, and what happens to a report.
> **Audience**: anyone using LilyForge, and whoever handles the reports.

## Where

| You have | Go to |
|---|---|
| A question, or something that is hard to understand | An issue, without a form. A question that was hard to answer is usually a fault in the documentation |
| Something that does not work | An issue, with the form that fits |
| A vulnerability | The private route in [SECURITY.md](../SECURITY.md). **Never a public issue** |
| An idea | The **Proposal** form. No new feature area is added before 1.0 |
| A question about the LilyPond language or its engraving | [The LilyPond community](https://lilypond.org/contact.html) |

Look at [KNOWN-ISSUES.md](KNOWN-ISSUES.md) first. LilyForge is maintained in spare time, by
volunteers, and promises no response time.

LilyForge sends nothing by itself. The maintainers learn about a problem only when somebody reports
it.

## If you have lost text

Do not uninstall, reset or delete anything. [DATA-RECOVERY.md](DATA-RECOVERY.md) explains the
Recovery Centre; unsaved text is in the `recovery` folder of LilyForge's data
([UNINSTALL.md](UNINSTALL.md) lists where that is). Copy that folder somewhere safe, then use the
**Crash or lost work** form. You do not have to send the text.

## What to send

1. **The version**: **Help → Copy System Information**, or `lilyforge --version`.
2. **The steps**, from opening LilyForge to the problem.
3. **A few bars that show it**, when it depends on the source. Delete everything that can go while
   the problem stays, then give the notes, titles and files names that say nothing about the piece.
4. **The diagnostic report**: **Help → Export Diagnostic Report…**. You see all of it before
   anything is saved.

## What not to send

An issue is public, and copies of it outlive its deletion.

- **No score you are not free to share**: not one under somebody's copyright, not one a client or a
  student gave you. Nobody will ask you for a whole score.
- **No recovery file, `session.json` or `trusted-projects.json`.** They hold the text of your scores
  or the paths of your folders.
- **No log you have not read.** LilyPond's output quotes your source and names your folders. The
  diagnostic report shortens paths and holds no source, but a name can still be in a message.

If a problem cannot be shown without something private, say so in the issue and describe it. A
maintainer will look for another way to reproduce it.

## What happens to a report

Every report is read and gets labels.

| Label | Meaning |
|---|---|
| `bug`, `enhancement`, `question`, `documentation` | What it is |
| `accessibility` | A barrier for somebody who uses a keyboard alone, a screen reader or another aid |
| `area: recovery`, `area: build`, `area: editor`, `area: preview`, `area: inspection`, `area: authoring`, `area: packaging` | The part of LilyForge |
| `P0` | Text or a project lost or changed without being asked, code run without the user's trust, or an application that cannot be opened at all |
| `P1` | A main task cannot be done, and there is no reasonable way round it |
| `P2` | A main task can be done another way, or a lesser one cannot be done |
| `P3` | An inconvenience, or a matter of appearance |
| `needs: reproducer` | Nobody else has seen it yet, and more detail is needed |
| `regression` | It worked in an earlier version |
| `duplicate`, `wontfix`, `invalid` | Closed, with a sentence that says why |

- **Loss of work is always `P0`**, however rare, and stays `P0` until a test reproduces it and
  passes with the fix.
- **A `P0` or a `P1` blocks the release candidate.** It is not lowered to let a release out.
- **A barrier to accessibility is weighed by what it prevents**, not by how many people meet it.
- A fix comes with a test that fails without it, and the issue is closed when the fix is merged,
  naming the version that will carry it.
- A report that cannot be reproduced stays open for as long as somebody can still answer. It is
  closed when nobody has for 30 days, and reopened as soon as someone does.
