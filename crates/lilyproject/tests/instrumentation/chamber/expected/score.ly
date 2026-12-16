\version "2.24.0"
\language "italiano"

\include "style/house-style.ily"

\include "music.ily"

\header {
  title = "Trio \"La Quaglia\""
  subtitle = "for clarinet, horn and piano"
  composer = "A. Composer"
  tagline = ##f
}

\paper {
  #(set-paper-size "a4landscape")
  indent = 28\mm
  short-indent = 11\mm
}

\score {
  <<
    \new Staff = "clarinet" \with {
      instrumentName = "Clarinet in A"
      shortInstrumentName = "Cl."
      midiInstrument = "clarinet"
    } \transpose do' la \clarinetMusic
    \new Staff = "horn" \with {
      instrumentName = "Horn in F"
      shortInstrumentName = "Hn."
      midiInstrument = "french horn"
    } \transpose do' fa \hornMusic
    \new PianoStaff = "piano" \with {
      instrumentName = "Piano"
      shortInstrumentName = "Pno."
      midiInstrument = "acoustic grand"
    } <<
      \new Staff = "piano-upper" \pianoUpperMusic
      \new Staff = "piano-lower" \pianoLowerMusic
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
