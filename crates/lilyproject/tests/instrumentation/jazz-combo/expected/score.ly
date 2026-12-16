\version "2.24.0"
\language "nederlands"

\include "music.ily"

\header {
  title = "Tune"
  tagline = ##f
}

\paper {
  #(set-paper-size "a4")
  indent = 32\mm
  short-indent = 17\mm
}

\score {
  <<
    \new StaffGroup = "horns" <<
      \new Staff = "trumpet-bb" \with {
        instrumentName = "Trumpet in B♭"
        shortInstrumentName = "Tpt."
        midiInstrument = "trumpet"
      } {
        \transposition bes
        \trumpetBbMusic
      }
      \new Staff = "tenor-sax" \with {
        instrumentName = "Tenor Saxophone"
        shortInstrumentName = "T. Sax."
        midiInstrument = "tenor sax"
      } {
        \transposition bes,
        \tenorSaxMusic
      }
    >>
    <<
      \new StaffGroup = "guitar" <<
        \new Staff = "guitar-notation" \with {
          instrumentName = "Guitar"
          shortInstrumentName = "Gtr."
          midiInstrument = "acoustic guitar (nylon)"
        } {
          \clef "treble_8"
          \guitarMusic
        }
        \new TabStaff = "guitar-tablature" \with {
          stringTunings = #guitar-tuning
          \remove Staff_performer
        } \guitarMusic
      >>
      \new StaffGroup = "bass-guitar" <<
        \new Staff = "bass-guitar-notation" \with {
          instrumentName = "Bass Guitar"
          shortInstrumentName = "Bass"
          midiInstrument = "electric bass (finger)"
        } {
          \clef "bass_8"
          \bassGuitarMusic
        }
        \new TabStaff = "bass-guitar-tablature" \with {
          stringTunings = #bass-tuning
          \remove Staff_performer
        } \bassGuitarMusic
      >>
      \new DrumStaff = "drums" \with {
        instrumentName = "Drums"
        shortInstrumentName = "Dr."
      } \drumsMusic
    >>
  >>
  \layout { }
  \midi {
    \context {
      \Score
      midiChannelMapping = #'instrument
    }
  }
}
