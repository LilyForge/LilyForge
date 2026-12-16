// SPDX-License-Identifier: MIT OR Apache-2.0

/*
 * The theme builder's page: editing a family of variants, painting the preview, the contrast list
 * and the problems, and importing and exporting files. Every rule lives in `theme-core.js`; this
 * file only connects it to the page.
 */

(function () {
  'use strict';

  var core = window.LilyForgeThemeCore;
  var STORAGE_KEY = 'lilyforge-theme-builder:draft';

  /** The colour editor's groups, by key prefix, in the order the design system declares them. */
  var GROUPS = [
    ['Surfaces', /^surface-/],
    ['Interaction states', /^element-/],
    ['Text', /^text-/],
    ['Borders', /^border/],
    ['Accent and focus', /^(accent|focus-ring)/],
    ['Status', /^(danger|warning|success)/],
    ['Evidence', /^evidence-/],
    ['Syntax', /^syntax-/],
    ['Scrollbars and shadows', /^(scrollbar-|shadow-color)/],
  ];

  function defaultState() {
    return {
      id: 'my-theme',
      name: 'My Theme',
      author: '',
      themes: [{ id: 'dark', name: 'My Theme Dark', base: 'dark', colors: {} }],
    };
  }

  function loadDraft() {
    try {
      var stored = window.localStorage.getItem(STORAGE_KEY);
      if (stored) {
        var read = core.fromDocument(JSON.parse(stored));
        if (read.state && read.state.themes.length > 0) return read.state;
      }
    } catch (error) {
      // No storage, or a draft from an older builder: start fresh.
    }
    return defaultState();
  }

  var state = loadDraft();
  var current = 0;
  // Until the id is edited by hand, it follows the name.
  var idFollowsName = state.id === slug(state.name);

  function saveDraft() {
    try {
      window.localStorage.setItem(STORAGE_KEY, JSON.stringify(core.toDocument(state)));
    } catch (error) {
      // The draft only survives the session; nothing else depends on it.
    }
  }

  function slug(text) {
    return String(text)
      .toLowerCase()
      .normalize('NFKD')
      .replace(/[̀-ͯ]/g, '')
      .replace(/[^a-z0-9]+/g, '-')
      .replace(/^-+|-+$/g, '')
      .slice(0, 64)
      .replace(/-+$/g, '');
  }

  function $(id) {
    return document.getElementById(id);
  }

  function element(tag, attributes, children) {
    var node = document.createElement(tag);
    Object.keys(attributes || {}).forEach(function (name) {
      if (name === 'text') node.textContent = attributes[name];
      else if (name === 'className') node.className = attributes[name];
      else node.setAttribute(name, attributes[name]);
    });
    (children || []).forEach(function (child) {
      node.appendChild(child);
    });
    return node;
  }

  function variant() {
    return state.themes[current];
  }

  // ---- Notices -------------------------------------------------------------------------------

  var noticeTimer = null;

  function notify(message, isError) {
    var notice = $('notice');
    notice.textContent = message;
    notice.className = 'tb-notice' + (isError ? ' is-error' : '');
    notice.hidden = false;
    window.clearTimeout(noticeTimer);
    if (!isError) {
      noticeTimer = window.setTimeout(function () {
        notice.hidden = true;
      }, 4000);
    }
  }

  // ---- Family and variants -------------------------------------------------------------------

  function renderFamily() {
    $('family-name').value = state.name;
    $('family-id').value = state.id;
    $('family-author').value = state.author;
  }

  function renderVariants() {
    var tabs = $('variant-tabs');
    tabs.textContent = '';
    state.themes.forEach(function (theme, index) {
      var tab = element('button', {
        type: 'button',
        role: 'tab',
        id: 'variant-tab-' + index,
        'aria-selected': String(index === current),
        'aria-controls': 'variant-panel',
        tabindex: index === current ? '0' : '-1',
        text: theme.name || theme.id || 'Untitled',
      });
      tab.addEventListener('click', function () {
        select(index);
      });
      tab.addEventListener('keydown', function (event) {
        var step = event.key === 'ArrowRight' ? 1 : event.key === 'ArrowLeft' ? -1 : 0;
        if (step) {
          event.preventDefault();
          select((index + step + state.themes.length) % state.themes.length);
          $('variant-tab-' + current).focus();
        }
      });
      tabs.appendChild(tab);
    });
    $('variant-panel').setAttribute('aria-labelledby', 'variant-tab-' + current);
    $('variant-remove').disabled = state.themes.length <= 1;
    $('variant-add').disabled = state.themes.length >= core.MAX_VARIANTS;
    $('variant-duplicate').disabled = state.themes.length >= core.MAX_VARIANTS;
    $('variant-name').value = variant().name;
    $('variant-id').value = variant().id;
    $('variant-base').value = variant().base;
  }

  function select(index) {
    current = index;
    renderVariants();
    renderColours();
    refresh();
  }

  function uniqueId(wanted) {
    var id = wanted;
    var suffix = 2;
    var taken = function (candidate) {
      return state.themes.some(function (theme) {
        return theme.id === candidate;
      });
    };
    while (taken(id)) {
      id = wanted + '-' + suffix;
      suffix += 1;
    }
    return id;
  }

  function uniqueName(wanted) {
    var name = wanted;
    var suffix = 2;
    var taken = function (candidate) {
      return state.themes.some(function (theme) {
        return theme.name === candidate;
      });
    };
    while (taken(name)) {
      name = wanted + ' ' + suffix;
      suffix += 1;
    }
    return name;
  }

  var BASE_LABELS = { light: 'Light', dark: 'Dark', 'high-contrast': 'High Contrast' };

  function addVariant(copy) {
    var from = variant();
    var base = copy ? from.base : from.base === 'dark' ? 'light' : 'dark';
    var colours = copy ? JSON.parse(JSON.stringify(from.colors)) : {};
    state.themes.push({
      id: uniqueId(copy ? from.id + '-copy' : base),
      name: uniqueName(copy ? from.name + ' Copy' : state.name + ' ' + BASE_LABELS[base]),
      base: base,
      colors: colours,
    });
    select(state.themes.length - 1);
  }

  // ---- Colours -------------------------------------------------------------------------------

  var rows = {};

  function hexOf(value) {
    return value.slice(0, 7);
  }

  function alphaOf(value) {
    return value.length === 9 ? Math.round((parseInt(value.slice(7, 9), 16) / 255) * 100) : 100;
  }

  function withAlpha(hex, percent) {
    if (percent >= 100) return hex;
    var byte = Math.max(0, Math.min(255, Math.round((percent / 100) * 255)));
    return hex + (byte < 16 ? '0' : '') + byte.toString(16);
  }

  function setColour(key, value) {
    if (value === '' || value === undefined) delete variant().colors[key];
    else variant().colors[key] = value;
    updateRow(key);
    refresh();
  }

  function renderColours() {
    var container = $('colours');
    container.textContent = '';
    rows = {};
    GROUPS.forEach(function (group) {
      var keys = core.KEYS.filter(function (key) {
        return group[1].test(key.key)
          && !GROUPS.some(function (earlier) {
            return earlier !== group && GROUPS.indexOf(earlier) < GROUPS.indexOf(group) && earlier[1].test(key.key);
          });
      });
      if (keys.length === 0) return;
      var count = element('span', { className: 'tb-group-count' });
      var summary = element('summary', { text: group[0] }, [count]);
      var details = element('details', { className: 'tb-group', open: '' }, [summary]);
      keys.forEach(function (key) {
        details.appendChild(colourRow(key));
      });
      details.countNode = count;
      details.keys = keys;
      container.appendChild(details);
    });
    core.KEYS.forEach(function (key) {
      updateRow(key.key);
    });
  }

  function colourRow(key) {
    var id = 'colour-' + key.key;
    var label = element('label', { for: id, className: 'tb-colour-label' }, [
      element('code', { text: key.key }),
      element('small', { text: key.description, title: key.description }),
    ]);
    var picker = element('input', { type: 'color', 'aria-label': key.key + ': pick a colour' });
    var text = element('input', {
      type: 'text',
      id: id,
      spellcheck: 'false',
      autocomplete: 'off',
      'aria-describedby': id + '-state',
    });
    var alpha = key.translucent
      ? element('input', {
        type: 'number',
        min: '0',
        max: '100',
        step: '1',
        className: 'tb-alpha',
        'aria-label': key.key + ': opacity in percent',
        title: 'Opacity, %',
      })
      : element('span', { className: 'tb-alpha-empty', text: 'opaque', title: 'This colour is always opaque' });
    var reset = element('button', { type: 'button', text: 'Reset', 'aria-label': 'Reset ' + key.key + ' to the base value' });
    var stateNode = element('span', { id: id + '-state', hidden: '' });
    var row = element('div', { className: 'tb-colour' }, [label, picker, text, alpha, reset, stateNode]);

    picker.addEventListener('input', function () {
      var effective = core.effectiveColors(variant())[key.key];
      setColour(key.key, key.translucent ? withAlpha(picker.value, alphaOf(effective)) : picker.value);
    });
    text.addEventListener('input', function () {
      setColour(key.key, text.value.trim());
    });
    if (key.translucent) {
      alpha.addEventListener('input', function () {
        var percent = Number(alpha.value);
        if (!isFinite(percent)) return;
        var effective = core.effectiveColors(variant())[key.key];
        setColour(key.key, withAlpha(hexOf(effective), Math.max(0, Math.min(100, percent))));
      });
    }
    reset.addEventListener('click', function () {
      setColour(key.key, '');
      text.focus();
    });

    rows[key.key] = { row: row, picker: picker, text: text, alpha: key.translucent ? alpha : null, reset: reset, state: stateNode };
    return row;
  }

  function updateRow(key) {
    var parts = rows[key];
    if (!parts) return;
    var own = variant().colors[key];
    var effective = core.effectiveColors(variant())[key];
    var problem = own === undefined ? null : core.colourProblem(key, own);
    parts.row.classList.toggle('is-set', own !== undefined);
    parts.row.classList.toggle('is-invalid', Boolean(problem));
    if (document.activeElement !== parts.text) parts.text.value = own === undefined ? '' : own;
    parts.text.placeholder = effective + ' (base)';
    parts.text.setAttribute('aria-invalid', String(Boolean(problem)));
    parts.picker.value = hexOf(effective);
    if (parts.alpha && document.activeElement !== parts.alpha) parts.alpha.value = String(alphaOf(effective));
    parts.reset.disabled = own === undefined;
    parts.state.textContent = problem || (own === undefined ? 'Inherited from the base theme' : 'Set by this theme');
  }

  function updateGroupCounts() {
    Array.prototype.forEach.call(document.querySelectorAll('.tb-group'), function (details) {
      var set = details.keys.filter(function (key) {
        return variant().colors[key.key] !== undefined;
      }).length;
      details.countNode.textContent = set ? set + ' of ' + details.keys.length + ' set' : '';
    });
  }

  // ---- Preview, contrast, problems -----------------------------------------------------------

  function paintPreview() {
    var colours = core.effectiveColors(variant());
    var preview = $('preview');
    core.KEYS.forEach(function (key) {
      preview.style.setProperty(key.property, colours[key.key]);
    });
    // The overlays Monaco paints behind text, derived the way `editor/monaco/theme.ts` derives them.
    preview.style.setProperty('--pv-line-highlight', hexOf(colours['text-primary']) + '0a');
    preview.style.setProperty('--pv-selection', hexOf(colours.accent) + '40');
    preview.style.setProperty('--pv-find', hexOf(colours.warning) + '55');
  }

  function renderContrast() {
    var report = core.contrastReport(variant());
    var colours = core.effectiveColors(variant());
    var failing = report.filter(function (pair) {
      return !pair.pass;
    }).length;
    $('contrast-summary').textContent = failing === 0
      ? 'Every pairing LilyForge renders clears WCAG AA in this variant.'
      : failing + ' of ' + report.length + ' pairings are below WCAG AA. Select one to edit its colour.';
    var list = $('contrast');
    list.textContent = '';
    report
      .slice()
      .sort(function (a, b) {
        return Number(a.pass) - Number(b.pass);
      })
      .forEach(function (pair) {
        var sample = element('span', { className: 'tb-sample', text: 'Aa' });
        sample.style.color = colours[pair.foreground];
        sample.style.background = colours[pair.background];
        var item = element('li', { tabindex: '0', title: 'Edit ' + pair.foreground }, [
          sample,
          element('span', { className: 'tb-pair', text: pair.foreground + ' on ' + pair.background }),
          element('span', { className: 'tb-ratio', text: pair.ratio.toFixed(2) + ' : 1 (≥ ' + pair.threshold + ')' }),
          element('span', { className: 'tb-verdict ' + (pair.pass ? 'is-pass' : 'is-fail'), text: pair.pass ? 'Pass' : 'Fail' }),
        ]);
        var edit = function () {
          focusKey(pair.foreground);
        };
        item.addEventListener('click', edit);
        item.addEventListener('keydown', function (event) {
          if (event.key === 'Enter' || event.key === ' ') {
            event.preventDefault();
            edit();
          }
        });
        list.appendChild(item);
      });
  }

  function focusKey(key) {
    var parts = rows[key];
    if (!parts) return;
    var details = parts.row.closest('details');
    if (details) details.open = true;
    parts.row.scrollIntoView({ block: 'center', behavior: 'smooth' });
    parts.text.focus({ preventScroll: true });
    parts.row.classList.add('is-flash');
    window.setTimeout(function () {
      parts.row.classList.remove('is-flash');
    }, 1200);
  }

  function renderProblems() {
    var problems = core.validate(state);
    var list = $('problems');
    list.textContent = '';
    if (problems.length === 0) {
      list.appendChild(element('li', { className: 'is-none', text: 'None: LilyForge will install this theme.' }));
    }
    problems.forEach(function (problem) {
      list.appendChild(element('li', {}, [element('code', { text: problem.field }), document.createTextNode(' ' + problem.message)]));
    });
    $('download').disabled = problems.length > 0;
    $('copy').disabled = problems.length > 0;
    return problems;
  }

  function refresh() {
    paintPreview();
    renderContrast();
    renderProblems();
    updateGroupCounts();
    saveDraft();
  }

  // ---- Import and export ---------------------------------------------------------------------

  function exported() {
    return JSON.stringify(core.toDocument(state), null, 2) + '\n';
  }

  function download() {
    var blob = new Blob([exported()], { type: 'application/json' });
    var link = element('a', { href: URL.createObjectURL(blob), download: (state.id || 'theme') + '.json' });
    document.body.appendChild(link);
    link.click();
    link.remove();
    window.setTimeout(function () {
      URL.revokeObjectURL(link.href);
    }, 1000);
    notify('Downloaded ' + (state.id || 'theme') + '.json. In LilyForge: Settings › Appearance › Install theme…');
  }

  function copy() {
    if (!navigator.clipboard) {
      notify('This browser does not allow copying from the page; use Download theme instead.', true);
      return;
    }
    navigator.clipboard.writeText(exported()).then(
      function () {
        notify('Copied the theme as JSON.');
      },
      function () {
        notify('The browser refused to copy; use Download theme instead.', true);
      },
    );
  }

  function importFile(file) {
    var reader = new FileReader();
    reader.onload = function () {
      var parsed;
      try {
        parsed = JSON.parse(String(reader.result));
      } catch (error) {
        notify(file.name + ' is not JSON: ' + error.message, true);
        return;
      }
      var read = core.fromDocument(parsed);
      if (!read.state || read.state.themes.length === 0) {
        notify(file.name + ': ' + (read.problems.join('; ') || 'it holds no themes'), true);
        return;
      }
      state = read.state;
      current = 0;
      idFollowsName = false;
      renderAll();
      notify(read.problems.length
        ? 'Imported ' + file.name + ', with changes: ' + read.problems.join('; ')
        : 'Imported ' + file.name + '.', read.problems.length > 0);
    };
    reader.onerror = function () {
      notify('Could not read ' + file.name + '.', true);
    };
    reader.readAsText(file);
  }

  // ---- Wiring --------------------------------------------------------------------------------

  function renderAll() {
    renderFamily();
    renderVariants();
    renderColours();
    refresh();
  }

  $('family-name').addEventListener('input', function (event) {
    var previous = state.name;
    state.name = event.target.value;
    if (idFollowsName) {
      state.id = slug(state.name);
      $('family-id').value = state.id;
    }
    // Variant names that were derived from the family name follow it too.
    state.themes.forEach(function (theme) {
      if (previous && theme.name.indexOf(previous + ' ') === 0) {
        theme.name = state.name + theme.name.slice(previous.length);
      }
    });
    renderVariants();
    refresh();
  });
  $('family-id').addEventListener('input', function (event) {
    state.id = event.target.value.trim();
    idFollowsName = false;
    refresh();
  });
  $('family-author').addEventListener('input', function (event) {
    state.author = event.target.value;
    refresh();
  });
  $('variant-name').addEventListener('input', function (event) {
    variant().name = event.target.value;
    $('variant-tab-' + current).textContent = variant().name || variant().id || 'Untitled';
    refresh();
  });
  $('variant-id').addEventListener('input', function (event) {
    variant().id = event.target.value.trim();
    refresh();
  });
  $('variant-base').addEventListener('change', function (event) {
    variant().base = event.target.value;
    core.KEYS.forEach(function (key) {
      updateRow(key.key);
    });
    refresh();
  });
  $('variant-add').addEventListener('click', function () {
    addVariant(false);
  });
  $('variant-duplicate').addEventListener('click', function () {
    addVariant(true);
  });
  $('variant-remove').addEventListener('click', function () {
    if (state.themes.length <= 1) return;
    if (!window.confirm('Remove the variant “' + (variant().name || variant().id) + '”?')) return;
    state.themes.splice(current, 1);
    select(Math.max(0, current - 1));
  });
  $('download').addEventListener('click', download);
  $('copy').addEventListener('click', copy);
  $('import').addEventListener('click', function () {
    $('import-file').click();
  });
  $('import-file').addEventListener('change', function (event) {
    var file = event.target.files && event.target.files[0];
    if (file) importFile(file);
    event.target.value = '';
  });

  renderAll();
})();
