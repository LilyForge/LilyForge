// SPDX-License-Identifier: MIT OR Apache-2.0

/*
 * The theme builder's model, with no DOM in it: the rules a theme file must follow, the colours a
 * variant ends up with once layered over its base, the document it exports, and the contrast of
 * every pairing the design system renders.
 *
 * The rules mirror `crates/lilybridge/src/theme.rs`, which is what LilyForge parses an installed
 * file with; `apps/lilyforge/src/design-system/themes/themeBuilder.test.ts` exports a document with
 * this module and `crates/lilybridge/tests/theme_builder.rs` parses it, so the two cannot come to
 * disagree about what a valid file is without a test failing.
 *
 * A classic script rather than a module, so the builder also works from a manual opened as local
 * files, where browsers refuse to load modules.
 */

(function (global) {
  'use strict';

  var data = global.LILYFORGE_THEME_DATA;
  var SCHEMA_VERSION = data.schemaVersion;
  var MAX_VARIANTS = 16;
  var MAX_ID_CHARS = 64;
  var MAX_NAME_CHARS = 128;
  var BASES = ['light', 'dark', 'high-contrast'];

  var KEYS = data.keys;
  var BY_KEY = {};
  KEYS.forEach(function (key) {
    BY_KEY[key.key] = key;
  });

  function isId(value) {
    return typeof value === 'string'
      && value.length > 0
      && value.length <= MAX_ID_CHARS
      && /^[a-z0-9]+(-[a-z0-9]+)*$/.test(value);
  }

  function nameProblem(value) {
    if (typeof value !== 'string' || value.trim() === '') return 'must not be empty';
    if ([...value].length > MAX_NAME_CHARS) return 'must be at most ' + MAX_NAME_CHARS + ' characters';
    if (/[\u0000-\u001f\u007f-\u009f]/.test(value)) return 'must not contain control characters';
    return null;
  }

  function colourProblem(key, value) {
    var info = BY_KEY[key];
    if (!info) return 'is not a colour a theme can set';
    if (typeof value !== 'string') return 'must be a colour written `#rrggbb`';
    if (/^#[0-9a-fA-F]{6}$/.test(value)) return null;
    if (/^#[0-9a-fA-F]{8}$/.test(value)) {
      return info.translucent
        ? null
        : '`' + value + '` has an alpha byte, and this colour must be opaque: write `#rrggbb`';
    }
    return info.translucent
      ? '`' + value + '` must be a colour written `#rrggbb` or `#rrggbbaa`'
      : '`' + value + '` must be a colour written `#rrggbb`';
  }

  /** Every rule a theme file breaks, as `{ field, message }`, in the order LilyForge checks them. */
  function validate(state) {
    var problems = [];
    function report(field, message) {
      problems.push({ field: field, message: message });
    }
    if (!isId(state.id)) {
      report('id', 'must be lowercase letters and digits, optionally joined by single hyphens, at most '
        + MAX_ID_CHARS + ' characters');
    }
    var familyName = nameProblem(state.name);
    if (familyName) report('name', familyName);
    if (state.author) {
      var author = nameProblem(state.author);
      if (author) report('author', author);
    }
    if (state.themes.length === 0) report('themes', 'must hold at least one theme');
    if (state.themes.length > MAX_VARIANTS) report('themes', 'may hold at most ' + MAX_VARIANTS + ' themes');
    var ids = {};
    var names = {};
    state.themes.forEach(function (variant, index) {
      var at = 'themes[' + index + '].';
      if (!isId(variant.id)) {
        report(at + 'id', 'must be lowercase letters and digits, optionally joined by single hyphens');
      } else if (ids[variant.id]) {
        report(at + 'id', '`' + variant.id + '` is used by another theme in this file');
      }
      ids[variant.id] = true;
      var variantName = nameProblem(variant.name);
      if (variantName) {
        report(at + 'name', variantName);
      } else if (names[variant.name]) {
        report(at + 'name', '`' + variant.name + '` is used by another theme in this file');
      }
      names[variant.name] = true;
      if (BASES.indexOf(variant.base) < 0) report(at + 'base', 'must be light, dark or high-contrast');
      Object.keys(variant.colors).forEach(function (key) {
        var problem = colourProblem(key, variant.colors[key]);
        if (problem) report(at + 'colors.' + key, problem);
      });
    });
    return problems;
  }

  /** The colour every key has in `variant`: its own where it sets one, its base's otherwise. */
  function effectiveColors(variant) {
    var base = data.bases[variant.base] || data.bases.dark;
    var colours = {};
    KEYS.forEach(function (key) {
      var own = variant.colors[key.key];
      colours[key.key] = (own && !colourProblem(key.key, own) ? own : base[key.key]).toLowerCase();
    });
    return colours;
  }

  /** The document LilyForge installs: only the colours each variant sets, in the design system's
   * own order, lowercased. */
  function toDocument(state) {
    var document = { 'schema-version': SCHEMA_VERSION, id: state.id, name: state.name };
    if (state.author) document.author = state.author;
    document.themes = state.themes.map(function (variant) {
      var colours = {};
      KEYS.forEach(function (key) {
        var value = variant.colors[key.key];
        if (value !== undefined) colours[key.key] = String(value).toLowerCase();
      });
      return { id: variant.id, name: variant.name, base: variant.base, colors: colours };
    });
    return document;
  }

  /**
   * Read a theme document back into the builder. Lenient where the builder can carry on — an
   * unknown key is dropped and reported rather than refusing the whole file — because the point is
   * to keep editing; `validate` still says what LilyForge would refuse.
   */
  function fromDocument(value) {
    var problems = [];
    if (!value || typeof value !== 'object' || Array.isArray(value)) {
      return { state: null, problems: ['not a LilyForge theme: expected a JSON object'] };
    }
    if (value['schema-version'] !== SCHEMA_VERSION) {
      problems.push('schema-version is ' + JSON.stringify(value['schema-version'])
        + ', and this builder writes version ' + SCHEMA_VERSION);
    }
    if (!Array.isArray(value.themes)) {
      return { state: null, problems: problems.concat(['not a LilyForge theme: `themes` must be a list']) };
    }
    var state = {
      id: typeof value.id === 'string' ? value.id : '',
      name: typeof value.name === 'string' ? value.name : '',
      author: typeof value.author === 'string' ? value.author : '',
      themes: value.themes.map(function (variant, index) {
        var colours = {};
        var source = variant && typeof variant.colors === 'object' && variant.colors ? variant.colors : {};
        Object.keys(source).forEach(function (key) {
          if (BY_KEY[key]) {
            if (source[key] !== null) colours[key] = source[key];
          } else {
            problems.push('themes[' + index + '].colors.' + key + ' is not a colour a theme can set; dropped');
          }
        });
        return {
          id: variant && typeof variant.id === 'string' ? variant.id : '',
          name: variant && typeof variant.name === 'string' ? variant.name : '',
          base: variant && BASES.indexOf(variant.base) >= 0 ? variant.base : 'dark',
          colors: colours,
        };
      }),
    };
    return { state: state, problems: problems };
  }

  function parseHex(hex) {
    var digits = hex.replace(/^#/, '');
    return {
      r: parseInt(digits.slice(0, 2), 16),
      g: parseInt(digits.slice(2, 4), 16),
      b: parseInt(digits.slice(4, 6), 16),
      a: digits.length === 8 ? parseInt(digits.slice(6, 8), 16) / 255 : 1,
    };
  }

  function linearise(channel) {
    var c = channel / 255;
    return c <= 0.03928 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
  }

  function luminance(rgb) {
    return 0.2126 * linearise(rgb.r) + 0.7152 * linearise(rgb.g) + 0.0722 * linearise(rgb.b);
  }

  /** The WCAG 2.1 contrast ratio of two colours — the same arithmetic as
   * `apps/lilyforge/src/design-system/tokens/contrast.ts`. */
  function contrastRatio(foreground, background) {
    var a = luminance(parseHex(foreground));
    var b = luminance(parseHex(background));
    return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
  }

  /** Every pairing the design system renders, with its ratio in `variant`. */
  function contrastReport(variant) {
    var colours = effectiveColors(variant);
    return data.pairs.map(function (pair) {
      var ratio = contrastRatio(colours[pair.foreground], colours[pair.background]);
      return {
        foreground: pair.foreground,
        background: pair.background,
        threshold: pair.threshold,
        kind: pair.kind,
        ratio: ratio,
        pass: ratio >= pair.threshold,
      };
    });
  }

  global.LilyForgeThemeCore = {
    KEYS: KEYS,
    BASES: BASES,
    MAX_VARIANTS: MAX_VARIANTS,
    isId: isId,
    colourProblem: colourProblem,
    validate: validate,
    effectiveColors: effectiveColors,
    toDocument: toDocument,
    fromDocument: fromDocument,
    contrastRatio: contrastRatio,
    contrastReport: contrastReport,
  };
})(window);
