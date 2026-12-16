\version "2.24.0"
% LilyPond inside Scheme inside LilyPond inside Scheme inside LilyPond: three nested
% #{ #} levels, each entered from Scheme and each returning to it. This is the case the
% mode-stack lexer exists for, and the one a lexer with a single flag
% for "am I in Scheme?" gets wrong.
deeplyNested =
#(define-music-function () ()
   #{
     c4
     #(make-sequential-music
        (list #{
                d4
                #(make-sequential-music (list #{ e4 f4 #}))
              #}))
     g4
   #})
{ \deeplyNested }
