# Themes and the theme builder

LilyForge ships three themes — **light**, **dark** and **high-contrast** — and installs others from
a JSON theme file. An installed theme starts from one of the three and changes only the colours it
names, so everything it leaves alone keeps LilyForge's own values, including colours added in later
versions.

## Making a theme

**[Open the theme builder](../theme-builder/index.html)**. It runs entirely in your browser; nothing
is uploaded.

1. Name the theme. The id follows the name until you edit it; it becomes the installed file's name,
   and installing a theme with the same id again replaces it.
2. Choose each variant's **base** — the built-in theme it starts from — and set the colours that
   should differ. Colours are grouped the way the workbench uses them: surfaces, interaction states,
   text, borders, accent and focus, status, evidence, the editor's syntax, scrollbars and shadows.
   An empty field is the base's colour, shown as its placeholder.
3. Watch the preview: a workbench painted only with the theme's own colours, with the editor's
   selection, current line and find highlights derived the way the real editor derives them.
4. Check **Contrast**. Every foreground/background pairing LilyForge renders is measured against
   WCAG AA — the same pairs the built-in themes are tested against on every change. A failing pair
   does not stop you, but it is text someone will struggle to read; select it to edit its colour.
5. **Download theme** once **Problems** is empty. It is disabled while the file would be refused.

Add more variants — a light and a dark one, say — with **Add variant**; each is offered separately
in LilyForge. Your work is kept in the browser between visits, and **Import…** reopens a theme file
you downloaded earlier, or anyone else's, to continue from it.

## Installing it

In LilyForge, **Settings → Appearance → Install theme…**, or **Theme: Install from File…** in the
command palette. The theme is applied at once and appears beside the built-in ones in Settings and
in the status bar. Installing a new version of the same theme updates it in place; **Remove** in
Settings deletes LilyForge's copy and leaves the file you installed from alone.

The file format, every colour key and what it colours, and the rules a file must follow are in
[`docs/THEMES.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/THEMES.md).
