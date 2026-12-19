// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The new-project wizard's bridge answers, taken from the real `lilyforge project templates`,
 * `project instruments`, `project generate --emit-spec` and `--dry-run --print` output for the
 * string quartet preset, so the screenshots show the wizard with what it really receives.
 */

export const TEMPLATES = {
  "templates": [
    {
      "id": "solo",
      "name": "Solo instrument",
      "description": "One staff, one instrument, a \\header and a \\layout"
    },
    {
      "id": "piano",
      "name": "Piano",
      "description": "PianoStaff, two staves, pedal marks"
    },
    {
      "id": "quartet",
      "name": "String quartet",
      "description": "Four staves in a StaffGroup, plus separate part entry points"
    },
    {
      "id": "satb",
      "name": "SATB choir",
      "description": "Four vocal staves with \\lyricmode and a piano reduction"
    },
    {
      "id": "leadsheet",
      "name": "Lead sheet",
      "description": "Melody, \\chordmode, lyrics"
    },
    {
      "id": "orchestral",
      "name": "Orchestral",
      "description": "A conductor score and generated part entry points, demonstrating include.paths"
    }
  ]
};

export const INSTRUMENTATION_CATALOG = {
  "instruments": [
    {
      "id": "piccolo",
      "family": "woodwinds",
      "spec": {
        "id": "piccolo",
        "kind": "piccolo",
        "name": "Piccolo",
        "short-name": "Picc.",
        "count": 1,
        "transposition": "c''",
        "staff": {
          "type": "single",
          "clef": "treble"
        },
        "midi-instrument": "piccolo",
        "part": true
      }
    },
    {
      "id": "flute",
      "family": "woodwinds",
      "spec": {
        "id": "flute",
        "kind": "flute",
        "name": "Flute",
        "short-name": "Fl.",
        "count": 1,
        "staff": {
          "type": "single",
          "clef": "treble"
        },
        "midi-instrument": "flute",
        "part": true
      }
    },
    {
      "id": "alto-flute",
      "family": "woodwinds",
      "spec": {
        "id": "alto-flute",
        "kind": "alto-flute",
        "name": "Alto Flute",
        "short-name": "A. Fl.",
        "count": 1,
        "transposition": "g",
        "staff": {
          "type": "single",
          "clef": "treble"
        },
        "midi-instrument": "flute",
        "part": true
      }
    },
    {
      "id": "oboe",
      "family": "woodwinds",
      "spec": {
        "id": "oboe",
        "kind": "oboe",
        "name": "Oboe",
        "short-name": "Ob.",
        "count": 1,
        "staff": {
          "type": "single",
          "clef": "treble"
        },
        "midi-instrument": "oboe",
        "part": true
      }
    },
    {
      "id": "english-horn",
      "family": "woodwinds",
      "spec": {
        "id": "english-horn",
        "kind": "english-horn",
        "name": "English Horn",
        "short-name": "E. H.",
        "count": 1,
        "transposition": "f",
        "staff": {
          "type": "single",
          "clef": "treble"
        },
        "midi-instrument": "english horn",
        "part": true
      }
    },
    {
      "id": "clarinet-eb",
      "family": "woodwinds",
      "spec": {
        "id": "clarinet-eb",
        "kind": "clarinet-eb",
        "name": "Clarinet in E\u266d",
        "short-name": "E\u266d Cl.",
        "count": 1,
        "transposition": "ees'",
        "staff": {
          "type": "single",
          "clef": "treble"
        },
        "midi-instrument": "clarinet",
        "part": true
      }
    },
    {
      "id": "clarinet-bb",
      "family": "woodwinds",
      "spec": {
        "id": "clarinet-bb",
        "kind": "clarinet-bb",
        "name": "Clarinet in B\u266d",
        "short-name": "Cl.",
        "count": 1,
        "transposition": "bes",
        "staff": {
          "type": "single",
          "clef": "treble"
        },
        "midi-instrument": "clarinet",
        "part": true
      }
    },
    {
      "id": "clarinet-a",
      "family": "woodwinds",
      "spec": {
        "id": "clarinet-a",
        "kind": "clarinet-a",
        "name": "Clarinet in A",
        "short-name": "Cl.",
        "count": 1,
        "transposition": "a",
        "staff": {
          "type": "single",
          "clef": "treble"
        },
        "midi-instrument": "clarinet",
        "part": true
      }
    },
    {
      "id": "bass-clarinet",
      "family": "woodwinds",
      "spec": {
        "id": "bass-clarinet",
        "kind": "bass-clarinet",
        "name": "Bass Clarinet in B\u266d",
        "short-name": "B. Cl.",
        "count": 1,
        "transposition": "bes,",
        "staff": {
          "type": "single",
          "clef": "treble"
        },
        "midi-instrument": "clarinet",
        "part": true
      }
    },
    {
      "id": "bassoon",
      "family": "woodwinds",
      "spec": {
        "id": "bassoon",
        "kind": "bassoon",
        "name": "Bassoon",
        "short-name": "Bsn.",
        "count": 1,
        "staff": {
          "type": "single",
          "clef": "bass"
        },
        "midi-instrument": "bassoon",
        "part": true
      }
    },
    {
      "id": "contrabassoon",
      "family": "woodwinds",
      "spec": {
        "id": "contrabassoon",
        "kind": "contrabassoon",
        "name": "Contrabassoon",
        "short-name": "Cbsn.",
        "count": 1,
        "transposition": "c",
        "staff": {
          "type": "single",
          "clef": "bass"
        },
        "midi-instrument": "bassoon",
        "part": true
      }
    },
    {
      "id": "soprano-sax",
      "family": "woodwinds",
      "spec": {
        "id": "soprano-sax",
        "kind": "soprano-sax",
        "name": "Soprano Saxophone",
        "short-name": "S. Sax.",
        "count": 1,
        "transposition": "bes",
        "staff": {
          "type": "single",
          "clef": "treble"
        },
        "midi-instrument": "soprano sax",
        "part": true
      }
    },
    {
      "id": "alto-sax",
      "family": "woodwinds",
      "spec": {
        "id": "alto-sax",
        "kind": "alto-sax",
        "name": "Alto Saxophone",
        "short-name": "A. Sax.",
        "count": 1,
        "transposition": "ees",
        "staff": {
          "type": "single",
          "clef": "treble"
        },
        "midi-instrument": "alto sax",
        "part": true
      }
    },
    {
      "id": "tenor-sax",
      "family": "woodwinds",
      "spec": {
        "id": "tenor-sax",
        "kind": "tenor-sax",
        "name": "Tenor Saxophone",
        "short-name": "T. Sax.",
        "count": 1,
        "transposition": "bes,",
        "staff": {
          "type": "single",
          "clef": "treble"
        },
        "midi-instrument": "tenor sax",
        "part": true
      }
    },
    {
      "id": "baritone-sax",
      "family": "woodwinds",
      "spec": {
        "id": "baritone-sax",
        "kind": "baritone-sax",
        "name": "Baritone Saxophone",
        "short-name": "B. Sax.",
        "count": 1,
        "transposition": "ees,",
        "staff": {
          "type": "single",
          "clef": "treble"
        },
        "midi-instrument": "baritone sax",
        "part": true
      }
    },
    {
      "id": "horn-f",
      "family": "brass",
      "spec": {
        "id": "horn-f",
        "kind": "horn-f",
        "name": "Horn in F",
        "short-name": "Hn.",
        "count": 1,
        "transposition": "f",
        "staff": {
          "type": "single",
          "clef": "treble"
        },
        "midi-instrument": "french horn",
        "part": true
      }
    },
    {
      "id": "trumpet-bb",
      "family": "brass",
      "spec": {
        "id": "trumpet-bb",
        "kind": "trumpet-bb",
        "name": "Trumpet in B\u266d",
        "short-name": "Tpt.",
        "count": 1,
        "transposition": "bes",
        "staff": {
          "type": "single",
          "clef": "treble"
        },
        "midi-instrument": "trumpet",
        "part": true
      }
    },
    {
      "id": "trumpet-c",
      "family": "brass",
      "spec": {
        "id": "trumpet-c",
        "kind": "trumpet-c",
        "name": "Trumpet in C",
        "short-name": "Tpt.",
        "count": 1,
        "staff": {
          "type": "single",
          "clef": "treble"
        },
        "midi-instrument": "trumpet",
        "part": true
      }
    },
    {
      "id": "trombone",
      "family": "brass",
      "spec": {
        "id": "trombone",
        "kind": "trombone",
        "name": "Trombone",
        "short-name": "Tbn.",
        "count": 1,
        "staff": {
          "type": "single",
          "clef": "bass"
        },
        "midi-instrument": "trombone",
        "part": true
      }
    },
    {
      "id": "bass-trombone",
      "family": "brass",
      "spec": {
        "id": "bass-trombone",
        "kind": "bass-trombone",
        "name": "Bass Trombone",
        "short-name": "B. Tbn.",
        "count": 1,
        "staff": {
          "type": "single",
          "clef": "bass"
        },
        "midi-instrument": "trombone",
        "part": true
      }
    },
    {
      "id": "tuba",
      "family": "brass",
      "spec": {
        "id": "tuba",
        "kind": "tuba",
        "name": "Tuba",
        "short-name": "Tba.",
        "count": 1,
        "staff": {
          "type": "single",
          "clef": "bass"
        },
        "midi-instrument": "tuba",
        "part": true
      }
    },
    {
      "id": "timpani",
      "family": "percussion",
      "spec": {
        "id": "timpani",
        "kind": "timpani",
        "name": "Timpani",
        "short-name": "Timp.",
        "count": 1,
        "staff": {
          "type": "single",
          "clef": "bass"
        },
        "midi-instrument": "timpani",
        "part": true
      }
    },
    {
      "id": "percussion",
      "family": "percussion",
      "spec": {
        "id": "percussion",
        "kind": "percussion",
        "name": "Percussion",
        "short-name": "Perc.",
        "count": 1,
        "staff": {
          "type": "percussion",
          "lines": 5
        },
        "part": true
      }
    },
    {
      "id": "triangle",
      "family": "percussion",
      "spec": {
        "id": "triangle",
        "kind": "triangle",
        "name": "Triangle",
        "short-name": "Tri.",
        "count": 1,
        "staff": {
          "type": "percussion",
          "lines": 1
        },
        "part": true
      }
    },
    {
      "id": "glockenspiel",
      "family": "percussion",
      "spec": {
        "id": "glockenspiel",
        "kind": "glockenspiel",
        "name": "Glockenspiel",
        "short-name": "Glock.",
        "count": 1,
        "transposition": "c'''",
        "staff": {
          "type": "single",
          "clef": "treble"
        },
        "midi-instrument": "glockenspiel",
        "part": true
      }
    },
    {
      "id": "xylophone",
      "family": "percussion",
      "spec": {
        "id": "xylophone",
        "kind": "xylophone",
        "name": "Xylophone",
        "short-name": "Xyl.",
        "count": 1,
        "transposition": "c''",
        "staff": {
          "type": "single",
          "clef": "treble"
        },
        "midi-instrument": "xylophone",
        "part": true
      }
    },
    {
      "id": "vibraphone",
      "family": "percussion",
      "spec": {
        "id": "vibraphone",
        "kind": "vibraphone",
        "name": "Vibraphone",
        "short-name": "Vib.",
        "count": 1,
        "staff": {
          "type": "single",
          "clef": "treble"
        },
        "midi-instrument": "vibraphone",
        "part": true
      }
    },
    {
      "id": "marimba",
      "family": "percussion",
      "spec": {
        "id": "marimba",
        "kind": "marimba",
        "name": "Marimba",
        "short-name": "Mar.",
        "count": 1,
        "staff": {
          "type": "grand",
          "staves": [
            "treble",
            "bass"
          ]
        },
        "midi-instrument": "marimba",
        "part": true
      }
    },
    {
      "id": "piano",
      "family": "keyboards",
      "spec": {
        "id": "piano",
        "kind": "piano",
        "name": "Piano",
        "short-name": "Pno.",
        "count": 1,
        "staff": {
          "type": "grand",
          "staves": [
            "treble",
            "bass"
          ]
        },
        "midi-instrument": "acoustic grand",
        "part": true
      }
    },
    {
      "id": "celesta",
      "family": "keyboards",
      "spec": {
        "id": "celesta",
        "kind": "celesta",
        "name": "Celesta",
        "short-name": "Cel.",
        "count": 1,
        "transposition": "c''",
        "staff": {
          "type": "grand",
          "staves": [
            "treble",
            "bass"
          ]
        },
        "midi-instrument": "celesta",
        "part": true
      }
    },
    {
      "id": "harpsichord",
      "family": "keyboards",
      "spec": {
        "id": "harpsichord",
        "kind": "harpsichord",
        "name": "Harpsichord",
        "short-name": "Hpd.",
        "count": 1,
        "staff": {
          "type": "grand",
          "staves": [
            "treble",
            "bass"
          ]
        },
        "midi-instrument": "harpsichord",
        "part": true
      }
    },
    {
      "id": "organ",
      "family": "keyboards",
      "spec": {
        "id": "organ",
        "kind": "organ",
        "name": "Organ",
        "short-name": "Org.",
        "count": 1,
        "staff": {
          "type": "grand",
          "staves": [
            "treble",
            "bass",
            "bass"
          ]
        },
        "midi-instrument": "church organ",
        "part": true
      }
    },
    {
      "id": "harp",
      "family": "plucked",
      "spec": {
        "id": "harp",
        "kind": "harp",
        "name": "Harp",
        "short-name": "Hp.",
        "count": 1,
        "staff": {
          "type": "grand",
          "staves": [
            "treble",
            "bass"
          ]
        },
        "midi-instrument": "orchestral harp",
        "part": true
      }
    },
    {
      "id": "guitar",
      "family": "plucked",
      "spec": {
        "id": "guitar",
        "kind": "guitar",
        "name": "Guitar",
        "short-name": "Gtr.",
        "count": 1,
        "staff": {
          "type": "tablature",
          "clef": "treble_8",
          "tuning": "guitar",
          "notation": true
        },
        "midi-instrument": "acoustic guitar (nylon)",
        "part": true
      }
    },
    {
      "id": "bass-guitar",
      "family": "plucked",
      "spec": {
        "id": "bass-guitar",
        "kind": "bass-guitar",
        "name": "Bass Guitar",
        "short-name": "Bass",
        "count": 1,
        "staff": {
          "type": "tablature",
          "clef": "bass_8",
          "tuning": "bass",
          "notation": true
        },
        "midi-instrument": "electric bass (finger)",
        "part": true
      }
    },
    {
      "id": "soprano",
      "family": "voices",
      "spec": {
        "id": "soprano",
        "kind": "soprano",
        "name": "Soprano",
        "short-name": "S.",
        "count": 1,
        "staff": {
          "type": "vocal",
          "clef": "treble",
          "lyrics": true
        },
        "midi-instrument": "choir aahs",
        "part": true
      }
    },
    {
      "id": "mezzo-soprano",
      "family": "voices",
      "spec": {
        "id": "mezzo-soprano",
        "kind": "mezzo-soprano",
        "name": "Mezzo-soprano",
        "short-name": "Mz.",
        "count": 1,
        "staff": {
          "type": "vocal",
          "clef": "treble",
          "lyrics": true
        },
        "midi-instrument": "choir aahs",
        "part": true
      }
    },
    {
      "id": "alto",
      "family": "voices",
      "spec": {
        "id": "alto",
        "kind": "alto",
        "name": "Alto",
        "short-name": "A.",
        "count": 1,
        "staff": {
          "type": "vocal",
          "clef": "treble",
          "lyrics": true
        },
        "midi-instrument": "choir aahs",
        "part": true
      }
    },
    {
      "id": "tenor",
      "family": "voices",
      "spec": {
        "id": "tenor",
        "kind": "tenor",
        "name": "Tenor",
        "short-name": "T.",
        "count": 1,
        "staff": {
          "type": "vocal",
          "clef": "treble_8",
          "lyrics": true
        },
        "midi-instrument": "choir aahs",
        "part": true
      }
    },
    {
      "id": "baritone",
      "family": "voices",
      "spec": {
        "id": "baritone",
        "kind": "baritone",
        "name": "Baritone",
        "short-name": "Bar.",
        "count": 1,
        "staff": {
          "type": "vocal",
          "clef": "bass",
          "lyrics": true
        },
        "midi-instrument": "choir aahs",
        "part": true
      }
    },
    {
      "id": "bass",
      "family": "voices",
      "spec": {
        "id": "bass",
        "kind": "bass",
        "name": "Bass",
        "short-name": "B.",
        "count": 1,
        "staff": {
          "type": "vocal",
          "clef": "bass",
          "lyrics": true
        },
        "midi-instrument": "choir aahs",
        "part": true
      }
    },
    {
      "id": "violin",
      "family": "strings",
      "spec": {
        "id": "violin",
        "kind": "violin",
        "name": "Violin",
        "short-name": "Vln.",
        "count": 1,
        "role": "section",
        "staff": {
          "type": "single",
          "clef": "treble"
        },
        "midi-instrument": "violin",
        "part": true
      }
    },
    {
      "id": "viola",
      "family": "strings",
      "spec": {
        "id": "viola",
        "kind": "viola",
        "name": "Viola",
        "short-name": "Vla.",
        "count": 1,
        "role": "section",
        "staff": {
          "type": "single",
          "clef": "alto"
        },
        "midi-instrument": "viola",
        "part": true
      }
    },
    {
      "id": "cello",
      "family": "strings",
      "spec": {
        "id": "cello",
        "kind": "cello",
        "name": "Cello",
        "short-name": "Vc.",
        "count": 1,
        "role": "section",
        "staff": {
          "type": "single",
          "clef": "bass"
        },
        "midi-instrument": "cello",
        "part": true
      }
    },
    {
      "id": "contrabass",
      "family": "strings",
      "spec": {
        "id": "contrabass",
        "kind": "contrabass",
        "name": "Contrabass",
        "short-name": "Cb.",
        "count": 1,
        "role": "section",
        "transposition": "c",
        "staff": {
          "type": "single",
          "clef": "bass"
        },
        "midi-instrument": "contrabass",
        "part": true
      }
    }
  ],
  "presets": [
    {
      "id": "orchestra",
      "name": "Orchestra",
      "description": "Paired winds, four horns, brass, timpani, percussion, harp and divided strings, with a study score and parts",
      "spec": {
        "spec-version": 1,
        "project": {
          "title": "Orchestra"
        },
        "music": {
          "lilypond-version": "2.24.0",
          "language": "nederlands",
          "pitch-entry": "relative",
          "key-tonic": "c",
          "key-mode": "major",
          "time": "4/4"
        },
        "layout": "per-instrument",
        "targets": {
          "full-score": {
            "enabled": true,
            "paper": {
              "size": "a3",
              "orientation": "portrait"
            },
            "pitch": "transposed",
            "midi": true
          },
          "study-score": {
            "enabled": true,
            "paper": {
              "size": "a4",
              "orientation": "portrait"
            },
            "pitch": "concert",
            "midi": false,
            "staff-size": 14
          },
          "parts": {
            "enabled": true,
            "paper": {
              "size": "a4",
              "orientation": "portrait"
            },
            "compress-rests": true
          }
        },
        "instruments": [
          {
            "id": "flute",
            "kind": "flute",
            "name": "Flute",
            "short-name": "Fl.",
            "count": 2,
            "combine": "part-combine",
            "staff": {
              "type": "single",
              "clef": "treble"
            },
            "midi-instrument": "flute",
            "part": true
          },
          {
            "id": "oboe",
            "kind": "oboe",
            "name": "Oboe",
            "short-name": "Ob.",
            "count": 2,
            "combine": "part-combine",
            "staff": {
              "type": "single",
              "clef": "treble"
            },
            "midi-instrument": "oboe",
            "part": true
          },
          {
            "id": "clarinet-bb",
            "kind": "clarinet-bb",
            "name": "Clarinet in B\u266d",
            "short-name": "Cl.",
            "count": 2,
            "combine": "part-combine",
            "transposition": "bes",
            "staff": {
              "type": "single",
              "clef": "treble"
            },
            "midi-instrument": "clarinet",
            "part": true
          },
          {
            "id": "bassoon",
            "kind": "bassoon",
            "name": "Bassoon",
            "short-name": "Bsn.",
            "count": 2,
            "combine": "part-combine",
            "staff": {
              "type": "single",
              "clef": "bass"
            },
            "midi-instrument": "bassoon",
            "part": true
          },
          {
            "id": "horn-f",
            "kind": "horn-f",
            "name": "Horn in F",
            "short-name": "Hn.",
            "count": 4,
            "transposition": "f",
            "staff": {
              "type": "single",
              "clef": "treble"
            },
            "midi-instrument": "french horn",
            "part": true
          },
          {
            "id": "trumpet-bb",
            "kind": "trumpet-bb",
            "name": "Trumpet in B\u266d",
            "short-name": "Tpt.",
            "count": 2,
            "combine": "part-combine",
            "transposition": "bes",
            "staff": {
              "type": "single",
              "clef": "treble"
            },
            "midi-instrument": "trumpet",
            "part": true
          },
          {
            "id": "trombone",
            "kind": "trombone",
            "name": "Trombone",
            "short-name": "Tbn.",
            "count": 2,
            "staff": {
              "type": "single",
              "clef": "bass"
            },
            "midi-instrument": "trombone",
            "part": true
          },
          {
            "id": "tuba",
            "kind": "tuba",
            "name": "Tuba",
            "short-name": "Tba.",
            "count": 1,
            "staff": {
              "type": "single",
              "clef": "bass"
            },
            "midi-instrument": "tuba",
            "part": true
          },
          {
            "id": "timpani",
            "kind": "timpani",
            "name": "Timpani",
            "short-name": "Timp.",
            "count": 1,
            "staff": {
              "type": "single",
              "clef": "bass"
            },
            "midi-instrument": "timpani",
            "part": true
          },
          {
            "id": "percussion",
            "kind": "percussion",
            "name": "Percussion",
            "short-name": "Perc.",
            "count": 1,
            "staff": {
              "type": "percussion",
              "lines": 5
            },
            "part": true
          },
          {
            "id": "harp",
            "kind": "harp",
            "name": "Harp",
            "short-name": "Hp.",
            "count": 1,
            "staff": {
              "type": "grand",
              "staves": [
                "treble",
                "bass"
              ]
            },
            "midi-instrument": "orchestral harp",
            "part": true
          },
          {
            "id": "violin-1",
            "kind": "violin",
            "name": "Violin I",
            "short-name": "Vln. I",
            "count": 1,
            "role": "section",
            "divisi": 2,
            "staff": {
              "type": "single",
              "clef": "treble"
            },
            "midi-instrument": "violin",
            "part": true
          },
          {
            "id": "violin-2",
            "kind": "violin",
            "name": "Violin II",
            "short-name": "Vln. II",
            "count": 1,
            "role": "section",
            "staff": {
              "type": "single",
              "clef": "treble"
            },
            "midi-instrument": "violin",
            "part": true
          },
          {
            "id": "viola",
            "kind": "viola",
            "name": "Viola",
            "short-name": "Vla.",
            "count": 1,
            "role": "section",
            "staff": {
              "type": "single",
              "clef": "alto"
            },
            "midi-instrument": "viola",
            "part": true
          },
          {
            "id": "cello",
            "kind": "cello",
            "name": "Cello",
            "short-name": "Vc.",
            "count": 1,
            "role": "section",
            "staff": {
              "type": "single",
              "clef": "bass"
            },
            "midi-instrument": "cello",
            "part": true
          },
          {
            "id": "contrabass",
            "kind": "contrabass",
            "name": "Contrabass",
            "short-name": "Cb.",
            "count": 1,
            "role": "section",
            "transposition": "c",
            "staff": {
              "type": "single",
              "clef": "bass"
            },
            "midi-instrument": "contrabass",
            "part": true
          }
        ],
        "groups": [
          {
            "id": "woodwinds",
            "kind": "bracket",
            "members": [
              "flute",
              "oboe",
              "clarinet-bb",
              "bassoon"
            ]
          },
          {
            "id": "brass",
            "kind": "bracket",
            "members": [
              "horn-f",
              "trumpet-bb",
              "trombone",
              "tuba"
            ]
          },
          {
            "id": "violins",
            "kind": "brace",
            "members": [
              "violin-1",
              "violin-2"
            ]
          },
          {
            "id": "strings",
            "kind": "bracket",
            "members": [
              "violins",
              "viola",
              "cello",
              "contrabass"
            ]
          }
        ]
      }
    },
    {
      "id": "string-quartet",
      "name": "String quartet",
      "description": "Two violins, viola and cello in a bracket, with parts",
      "spec": {
        "spec-version": 1,
        "project": {
          "title": "String Quartet"
        },
        "music": {
          "lilypond-version": "2.24.0",
          "language": "nederlands",
          "pitch-entry": "relative",
          "key-tonic": "c",
          "key-mode": "major",
          "time": "4/4"
        },
        "layout": "per-instrument",
        "targets": {
          "full-score": {
            "enabled": true,
            "paper": {
              "size": "a4",
              "orientation": "portrait"
            },
            "pitch": "transposed",
            "midi": true
          },
          "study-score": {
            "enabled": false,
            "paper": {
              "size": "a4",
              "orientation": "portrait"
            },
            "pitch": "concert",
            "midi": false,
            "staff-size": 14
          },
          "parts": {
            "enabled": true,
            "paper": {
              "size": "a4",
              "orientation": "portrait"
            },
            "compress-rests": true
          }
        },
        "instruments": [
          {
            "id": "violin-1",
            "kind": "violin",
            "name": "Violin I",
            "short-name": "Vln. I",
            "count": 1,
            "staff": {
              "type": "single",
              "clef": "treble"
            },
            "midi-instrument": "violin",
            "part": true
          },
          {
            "id": "violin-2",
            "kind": "violin",
            "name": "Violin II",
            "short-name": "Vln. II",
            "count": 1,
            "staff": {
              "type": "single",
              "clef": "treble"
            },
            "midi-instrument": "violin",
            "part": true
          },
          {
            "id": "viola",
            "kind": "viola",
            "name": "Viola",
            "short-name": "Vla.",
            "count": 1,
            "staff": {
              "type": "single",
              "clef": "alto"
            },
            "midi-instrument": "viola",
            "part": true
          },
          {
            "id": "cello",
            "kind": "cello",
            "name": "Cello",
            "short-name": "Vc.",
            "count": 1,
            "staff": {
              "type": "single",
              "clef": "bass"
            },
            "midi-instrument": "cello",
            "part": true
          }
        ],
        "groups": [
          {
            "id": "quartet",
            "kind": "bracket",
            "members": [
              "violin-1",
              "violin-2",
              "viola",
              "cello"
            ]
          }
        ]
      }
    },
    {
      "id": "wind-quintet",
      "name": "Wind quintet",
      "description": "Flute, oboe, clarinet in B\u266d, horn in F and bassoon, with parts",
      "spec": {
        "spec-version": 1,
        "project": {
          "title": "Wind Quintet"
        },
        "music": {
          "lilypond-version": "2.24.0",
          "language": "nederlands",
          "pitch-entry": "relative",
          "key-tonic": "c",
          "key-mode": "major",
          "time": "4/4"
        },
        "layout": "per-instrument",
        "targets": {
          "full-score": {
            "enabled": true,
            "paper": {
              "size": "a4",
              "orientation": "portrait"
            },
            "pitch": "transposed",
            "midi": true
          },
          "study-score": {
            "enabled": false,
            "paper": {
              "size": "a4",
              "orientation": "portrait"
            },
            "pitch": "concert",
            "midi": false,
            "staff-size": 14
          },
          "parts": {
            "enabled": true,
            "paper": {
              "size": "a4",
              "orientation": "portrait"
            },
            "compress-rests": true
          }
        },
        "instruments": [
          {
            "id": "flute",
            "kind": "flute",
            "name": "Flute",
            "short-name": "Fl.",
            "count": 1,
            "staff": {
              "type": "single",
              "clef": "treble"
            },
            "midi-instrument": "flute",
            "part": true
          },
          {
            "id": "oboe",
            "kind": "oboe",
            "name": "Oboe",
            "short-name": "Ob.",
            "count": 1,
            "staff": {
              "type": "single",
              "clef": "treble"
            },
            "midi-instrument": "oboe",
            "part": true
          },
          {
            "id": "clarinet-bb",
            "kind": "clarinet-bb",
            "name": "Clarinet in B\u266d",
            "short-name": "Cl.",
            "count": 1,
            "transposition": "bes",
            "staff": {
              "type": "single",
              "clef": "treble"
            },
            "midi-instrument": "clarinet",
            "part": true
          },
          {
            "id": "horn-f",
            "kind": "horn-f",
            "name": "Horn in F",
            "short-name": "Hn.",
            "count": 1,
            "transposition": "f",
            "staff": {
              "type": "single",
              "clef": "treble"
            },
            "midi-instrument": "french horn",
            "part": true
          },
          {
            "id": "bassoon",
            "kind": "bassoon",
            "name": "Bassoon",
            "short-name": "Bsn.",
            "count": 1,
            "staff": {
              "type": "single",
              "clef": "bass"
            },
            "midi-instrument": "bassoon",
            "part": true
          }
        ],
        "groups": [
          {
            "id": "quintet",
            "kind": "bracket",
            "members": [
              "flute",
              "oboe",
              "clarinet-bb",
              "horn-f",
              "bassoon"
            ]
          }
        ]
      }
    },
    {
      "id": "satb-piano",
      "name": "SATB choir and piano",
      "description": "Four voices with lyrics in a choir staff, and a piano",
      "spec": {
        "spec-version": 1,
        "project": {
          "title": "Anthem"
        },
        "music": {
          "lilypond-version": "2.24.0",
          "language": "nederlands",
          "pitch-entry": "relative",
          "key-tonic": "c",
          "key-mode": "major",
          "time": "4/4"
        },
        "layout": "per-instrument",
        "targets": {
          "full-score": {
            "enabled": true,
            "paper": {
              "size": "a4",
              "orientation": "portrait"
            },
            "pitch": "transposed",
            "midi": true
          },
          "study-score": {
            "enabled": false,
            "paper": {
              "size": "a4",
              "orientation": "portrait"
            },
            "pitch": "concert",
            "midi": false,
            "staff-size": 14
          },
          "parts": {
            "enabled": true,
            "paper": {
              "size": "a4",
              "orientation": "portrait"
            },
            "compress-rests": true
          }
        },
        "instruments": [
          {
            "id": "soprano",
            "kind": "soprano",
            "name": "Soprano",
            "short-name": "S.",
            "count": 1,
            "staff": {
              "type": "vocal",
              "clef": "treble",
              "lyrics": true
            },
            "midi-instrument": "choir aahs",
            "part": true
          },
          {
            "id": "alto",
            "kind": "alto",
            "name": "Alto",
            "short-name": "A.",
            "count": 1,
            "staff": {
              "type": "vocal",
              "clef": "treble",
              "lyrics": true
            },
            "midi-instrument": "choir aahs",
            "part": true
          },
          {
            "id": "tenor",
            "kind": "tenor",
            "name": "Tenor",
            "short-name": "T.",
            "count": 1,
            "staff": {
              "type": "vocal",
              "clef": "treble_8",
              "lyrics": true
            },
            "midi-instrument": "choir aahs",
            "part": true
          },
          {
            "id": "bass",
            "kind": "bass",
            "name": "Bass",
            "short-name": "B.",
            "count": 1,
            "staff": {
              "type": "vocal",
              "clef": "bass",
              "lyrics": true
            },
            "midi-instrument": "choir aahs",
            "part": true
          },
          {
            "id": "piano",
            "kind": "piano",
            "name": "Piano",
            "short-name": "Pno.",
            "count": 1,
            "staff": {
              "type": "grand",
              "staves": [
                "treble",
                "bass"
              ]
            },
            "midi-instrument": "acoustic grand",
            "part": false
          }
        ],
        "groups": [
          {
            "id": "choir",
            "kind": "choir",
            "members": [
              "soprano",
              "alto",
              "tenor",
              "bass"
            ]
          }
        ]
      }
    },
    {
      "id": "jazz-combo",
      "name": "Jazz combo",
      "description": "Trumpet, tenor saxophone, guitar and bass with tablature, and drums",
      "spec": {
        "spec-version": 1,
        "project": {
          "title": "Tune"
        },
        "music": {
          "lilypond-version": "2.24.0",
          "language": "nederlands",
          "pitch-entry": "relative",
          "key-tonic": "c",
          "key-mode": "major",
          "time": "4/4"
        },
        "layout": "shared-music",
        "targets": {
          "full-score": {
            "enabled": true,
            "paper": {
              "size": "a4",
              "orientation": "portrait"
            },
            "pitch": "transposed",
            "midi": true
          },
          "study-score": {
            "enabled": false,
            "paper": {
              "size": "a4",
              "orientation": "portrait"
            },
            "pitch": "concert",
            "midi": false,
            "staff-size": 14
          },
          "parts": {
            "enabled": true,
            "paper": {
              "size": "a4",
              "orientation": "portrait"
            },
            "compress-rests": true
          }
        },
        "instruments": [
          {
            "id": "trumpet-bb",
            "kind": "trumpet-bb",
            "name": "Trumpet in B\u266d",
            "short-name": "Tpt.",
            "count": 1,
            "transposition": "bes",
            "staff": {
              "type": "single",
              "clef": "treble"
            },
            "midi-instrument": "trumpet",
            "part": true
          },
          {
            "id": "tenor-sax",
            "kind": "tenor-sax",
            "name": "Tenor Saxophone",
            "short-name": "T. Sax.",
            "count": 1,
            "transposition": "bes,",
            "staff": {
              "type": "single",
              "clef": "treble"
            },
            "midi-instrument": "tenor sax",
            "part": true
          },
          {
            "id": "guitar",
            "kind": "guitar",
            "name": "Guitar",
            "short-name": "Gtr.",
            "count": 1,
            "staff": {
              "type": "tablature",
              "clef": "treble_8",
              "tuning": "guitar",
              "notation": true
            },
            "midi-instrument": "acoustic guitar (nylon)",
            "part": true
          },
          {
            "id": "bass-guitar",
            "kind": "bass-guitar",
            "name": "Bass Guitar",
            "short-name": "Bass",
            "count": 1,
            "staff": {
              "type": "tablature",
              "clef": "bass_8",
              "tuning": "bass",
              "notation": true
            },
            "midi-instrument": "electric bass (finger)",
            "part": true
          },
          {
            "id": "drums",
            "kind": "percussion",
            "name": "Drums",
            "short-name": "Dr.",
            "count": 1,
            "staff": {
              "type": "percussion",
              "lines": 5
            },
            "part": true
          }
        ],
        "groups": [
          {
            "id": "horns",
            "kind": "bracket",
            "members": [
              "trumpet-bb",
              "tenor-sax"
            ]
          },
          {
            "id": "rhythm",
            "kind": "none",
            "members": [
              "guitar",
              "bass-guitar",
              "drums"
            ]
          }
        ]
      }
    }
  ],
  "clefs": [
    "treble",
    "violin",
    "G",
    "french",
    "soprano",
    "mezzosoprano",
    "alto",
    "C",
    "tenor",
    "baritone",
    "varbaritone",
    "bass",
    "F",
    "subbass",
    "treble_8",
    "treble^8",
    "G_8",
    "bass_8",
    "bass^8"
  ],
  "tunings": [
    "guitar",
    "guitar-seven-string",
    "guitar-drop-d",
    "bass",
    "bass-four-string",
    "bass-five-string",
    "mandolin",
    "ukulele",
    "violin",
    "viola",
    "cello",
    "double-bass"
  ],
  "paper-sizes": [
    "a3",
    "a4",
    "a5",
    "b4",
    "b5",
    "legal",
    "letter",
    "tabloid"
  ],
  "midi-instruments": [
    "acoustic grand",
    "harpsichord",
    "violin",
    "viola",
    "cello",
    "contrabass",
    "trumpet",
    "trombone",
    "french horn",
    "flute",
    "oboe",
    "clarinet",
    "bassoon",
    "choir aahs"
  ],
  "languages": [
    {
      "release": "2.24.0",
      "languages": [
        "nederlands",
        "catalan",
        "deutsch",
        "english",
        "espanol",
        "italiano",
        "norsk",
        "portugues",
        "suomi",
        "svenska",
        "vlaams"
      ]
    }
  ],
  "oldest-lilypond": "2.24.0",
  "spec-version": 1
};

export const QUARTET_PREVIEW = {
  "problems": [],
  "project": {
    "files": [
      {
        "path": "lilyforge.toml",
        "kind": "manifest",
        "contents": "manifest_version = 2\n\n[project]\nname = \"quartet\"\ntitle = \"String Quartet\"\n\n[lilypond]\nversion = \">=2.24.0\"\n\n[build]\noutput-dir = \"out\"\n\n[[entry]]\npath = \"score.ly\"\nname = \"Full score\"\ndefault = true\nrole = \"score\"\n\n[[entry]]\npath = \"parts/violin-1.ly\"\nname = \"Violin I\"\nrole = \"part\"\n\n[[entry]]\npath = \"parts/violin-2.ly\"\nname = \"Violin II\"\nrole = \"part\"\n\n[[entry]]\npath = \"parts/viola.ly\"\nname = \"Viola\"\nrole = \"part\"\n\n[[entry]]\npath = \"parts/cello.ly\"\nname = \"Cello\"\nrole = \"part\"\n"
      },
      {
        "path": "score.ly",
        "kind": "full-score",
        "contents": "\\version \"2.24.0\"\n\\language \"nederlands\"\n\n\\include \"music/global.ily\"\n\\include \"music/violin-1.ily\"\n\\include \"music/violin-2.ily\"\n\\include \"music/viola.ily\"\n\\include \"music/cello.ily\"\n\n\\header {\n  title = \"String Quartet\"\n  tagline = ##f\n}\n\n\\paper {\n  #(set-paper-size \"a4\")\n  indent = 21\\mm\n  short-indent = 17\\mm\n}\n\n\\score {\n  <<\n    \\new StaffGroup = \"quartet\" <<\n      \\new Staff = \"violin-1\" \\with {\n        instrumentName = \"Violin I\"\n        shortInstrumentName = \"Vln. I\"\n        midiInstrument = \"violin\"\n      } \\violinOneMusic\n      \\new Staff = \"violin-2\" \\with {\n        instrumentName = \"Violin II\"\n        shortInstrumentName = \"Vln. II\"\n        midiInstrument = \"violin\"\n      } \\violinTwoMusic\n      \\new Staff = \"viola\" \\with {\n        instrumentName = \"Viola\"\n        shortInstrumentName = \"Vla.\"\n        midiInstrument = \"viola\"\n      } \\violaMusic\n      \\new Staff = \"cello\" \\with {\n        instrumentName = \"Cello\"\n        shortInstrumentName = \"Vc.\"\n        midiInstrument = \"cello\"\n      } \\celloMusic\n    >>\n  >>\n  \\layout { }\n  \\midi {\n    \\context {\n      \\Score\n      midiChannelMapping = #'instrument\n    }\n  }\n}\n"
      },
      {
        "path": "parts/violin-1.ly",
        "kind": "part",
        "contents": "\\version \"2.24.0\"\n\\language \"nederlands\"\n\n\\include \"../music/global.ily\"\n\\include \"../music/violin-1.ily\"\n\n\\header {\n  title = \"String Quartet\"\n  instrument = \"Violin I\"\n  tagline = ##f\n}\n\n\\paper {\n  #(set-paper-size \"a4\")\n}\n\n\\score {\n  \\new Staff \\violinOneMusic\n  \\layout {\n    \\context {\n      \\Score\n      skipBars = ##t\n    }\n  }\n}\n"
      },
      {
        "path": "parts/violin-2.ly",
        "kind": "part",
        "contents": "\\version \"2.24.0\"\n\\language \"nederlands\"\n\n\\include \"../music/global.ily\"\n\\include \"../music/violin-2.ily\"\n\n\\header {\n  title = \"String Quartet\"\n  instrument = \"Violin II\"\n  tagline = ##f\n}\n\n\\paper {\n  #(set-paper-size \"a4\")\n}\n\n\\score {\n  \\new Staff \\violinTwoMusic\n  \\layout {\n    \\context {\n      \\Score\n      skipBars = ##t\n    }\n  }\n}\n"
      },
      {
        "path": "parts/viola.ly",
        "kind": "part",
        "contents": "\\version \"2.24.0\"\n\\language \"nederlands\"\n\n\\include \"../music/global.ily\"\n\\include \"../music/viola.ily\"\n\n\\header {\n  title = \"String Quartet\"\n  instrument = \"Viola\"\n  tagline = ##f\n}\n\n\\paper {\n  #(set-paper-size \"a4\")\n}\n\n\\score {\n  \\new Staff \\violaMusic\n  \\layout {\n    \\context {\n      \\Score\n      skipBars = ##t\n    }\n  }\n}\n"
      },
      {
        "path": "parts/cello.ly",
        "kind": "part",
        "contents": "\\version \"2.24.0\"\n\\language \"nederlands\"\n\n\\include \"../music/global.ily\"\n\\include \"../music/cello.ily\"\n\n\\header {\n  title = \"String Quartet\"\n  instrument = \"Cello\"\n  tagline = ##f\n}\n\n\\paper {\n  #(set-paper-size \"a4\")\n}\n\n\\score {\n  \\new Staff \\celloMusic\n  \\layout {\n    \\context {\n      \\Score\n      skipBars = ##t\n    }\n  }\n}\n"
      },
      {
        "path": "music/global.ily",
        "kind": "music",
        "contents": "\\version \"2.24.0\"\n\\language \"nederlands\"\n\nglobal = {\n  \\key c \\major\n  \\time 4/4\n}\n"
      },
      {
        "path": "music/violin-1.ily",
        "kind": "music",
        "contents": "\\version \"2.24.0\"\n\\language \"nederlands\"\n\nviolinOneMusic = \\relative c'' {\n  \\clef treble\n  \\global\n  R1\n}\n"
      },
      {
        "path": "music/violin-2.ily",
        "kind": "music",
        "contents": "\\version \"2.24.0\"\n\\language \"nederlands\"\n\nviolinTwoMusic = \\relative c'' {\n  \\clef treble\n  \\global\n  R1\n}\n"
      },
      {
        "path": "music/viola.ily",
        "kind": "music",
        "contents": "\\version \"2.24.0\"\n\\language \"nederlands\"\n\nviolaMusic = \\relative c' {\n  \\clef alto\n  \\global\n  R1\n}\n"
      },
      {
        "path": "music/cello.ily",
        "kind": "music",
        "contents": "\\version \"2.24.0\"\n\\language \"nederlands\"\n\ncelloMusic = \\relative c {\n  \\clef bass\n  \\global\n  R1\n}\n"
      }
    ],
    "targets": [
      {
        "entry": "score.ly",
        "name": "Full score",
        "role": "score",
        "default": true
      },
      {
        "entry": "parts/violin-1.ly",
        "name": "Violin I",
        "role": "part",
        "default": false
      },
      {
        "entry": "parts/violin-2.ly",
        "name": "Violin II",
        "role": "part",
        "default": false
      },
      {
        "entry": "parts/viola.ly",
        "name": "Viola",
        "role": "part",
        "default": false
      },
      {
        "entry": "parts/cello.ly",
        "name": "Cello",
        "role": "part",
        "default": false
      }
    ],
    "warnings": []
  },
  "destination": null
};
