\version "2.24.0"
\language "nederlands"

\include "music/global.ily"
\include "music/flute.ily"
\include "music/oboe.ily"
\include "music/clarinet-bb.ily"
\include "music/bassoon.ily"
\include "music/horn-f.ily"
\include "music/trumpet-bb.ily"
\include "music/trombone.ily"
\include "music/tuba.ily"
\include "music/timpani.ily"
\include "music/percussion.ily"
\include "music/harp.ily"
\include "music/violin-1.ily"
\include "music/violin-2.ily"
\include "music/viola.ily"
\include "music/cello.ily"
\include "music/contrabass.ily"

\header {
  title = "Orchestra"
  tagline = ##f
}

\paper {
  #(set-paper-size "a3")
  indent = 40\mm
  short-indent = 21\mm
}

\score {
  <<
    \new StaffGroup = "woodwinds" <<
      \new Staff = "flute" \with {
        instrumentName = "Flute 1, 2"
        shortInstrumentName = "Fl. 1, 2"
        midiInstrument = "flute"
      } \fluteMusic
      \new Staff = "oboe" \with {
        instrumentName = "Oboe 1, 2"
        shortInstrumentName = "Ob. 1, 2"
        midiInstrument = "oboe"
      } \oboeMusic
      \new Staff = "clarinet-bb" \with {
        instrumentName = "Clarinet in B♭ 1, 2"
        shortInstrumentName = "Cl. 1, 2"
        midiInstrument = "clarinet"
      } {
        \transposition bes
        \clarinetBbMusic
      }
      \new Staff = "bassoon" \with {
        instrumentName = "Bassoon 1, 2"
        shortInstrumentName = "Bsn. 1, 2"
        midiInstrument = "bassoon"
      } \bassoonMusic
    >>
    \new StaffGroup = "brass" <<
      \new Staff = "horn-f-1" \with {
        instrumentName = "Horn in F 1"
        shortInstrumentName = "Hn. 1"
        midiInstrument = "french horn"
      } {
        \transposition f
        \hornFOneMusic
      }
      \new Staff = "horn-f-2" \with {
        instrumentName = "Horn in F 2"
        shortInstrumentName = "Hn. 2"
        midiInstrument = "french horn"
      } {
        \transposition f
        \hornFTwoMusic
      }
      \new Staff = "horn-f-3" \with {
        instrumentName = "Horn in F 3"
        shortInstrumentName = "Hn. 3"
        midiInstrument = "french horn"
      } {
        \transposition f
        \hornFThreeMusic
      }
      \new Staff = "horn-f-4" \with {
        instrumentName = "Horn in F 4"
        shortInstrumentName = "Hn. 4"
        midiInstrument = "french horn"
      } {
        \transposition f
        \hornFFourMusic
      }
      \new Staff = "trumpet-bb" \with {
        instrumentName = "Trumpet in B♭ 1, 2"
        shortInstrumentName = "Tpt. 1, 2"
        midiInstrument = "trumpet"
      } {
        \transposition bes
        \trumpetBbMusic
      }
      \new Staff = "trombone-1" \with {
        instrumentName = "Trombone 1"
        shortInstrumentName = "Tbn. 1"
        midiInstrument = "trombone"
      } \tromboneOneMusic
      \new Staff = "trombone-2" \with {
        instrumentName = "Trombone 2"
        shortInstrumentName = "Tbn. 2"
        midiInstrument = "trombone"
      } \tromboneTwoMusic
      \new Staff = "tuba" \with {
        instrumentName = "Tuba"
        shortInstrumentName = "Tba."
        midiInstrument = "tuba"
      } \tubaMusic
    >>
    \new Staff = "timpani" \with {
      instrumentName = "Timpani"
      shortInstrumentName = "Timp."
      midiInstrument = "timpani"
    } \timpaniMusic
    \new DrumStaff = "percussion" \with {
      instrumentName = "Percussion"
      shortInstrumentName = "Perc."
    } \percussionMusic
    \new PianoStaff = "harp" \with {
      instrumentName = "Harp"
      shortInstrumentName = "Hp."
      midiInstrument = "orchestral harp"
    } <<
      \new Staff = "harp-upper" \harpUpperMusic
      \new Staff = "harp-lower" \harpLowerMusic
    >>
    \new StaffGroup = "strings" <<
      \new GrandStaff = "violins" <<
        \new StaffGroup = "violin-1-divisi" \with {
          systemStartDelimiter = #'SystemStartSquare
        } <<
          \new Staff = "violin-1" \with {
            instrumentName = "Violin I"
            shortInstrumentName = "Vln. I"
            midiInstrument = "violin"
          } \violinOneMusic
          \new Staff = "violin-1-a" \with {
            \RemoveAllEmptyStaves
            instrumentName = "Violin I a"
            shortInstrumentName = "Vln. I a"
            midiInstrument = "violin"
          } \violinOneDivisiAMusic
          \new Staff = "violin-1-b" \with {
            \RemoveAllEmptyStaves
            instrumentName = "Violin I b"
            shortInstrumentName = "Vln. I b"
            midiInstrument = "violin"
          } \violinOneDivisiBMusic
        >>
        \new Staff = "violin-2" \with {
          instrumentName = "Violin II"
          shortInstrumentName = "Vln. II"
          midiInstrument = "violin"
        } \violinTwoMusic
      >>
      \new Staff = "viola" \with {
        instrumentName = "Viola"
        shortInstrumentName = "Vla."
        midiInstrument = "viola"
      } \violaMusic
      \new Staff = "cello" \with {
        instrumentName = "Cello"
        shortInstrumentName = "Vc."
        midiInstrument = "cello"
      } \celloMusic
      \new Staff = "contrabass" \with {
        instrumentName = "Contrabass"
        shortInstrumentName = "Cb."
        midiInstrument = "contrabass"
      } {
        \transposition c
        \contrabassMusic
      }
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
