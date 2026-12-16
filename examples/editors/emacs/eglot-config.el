;; SPDX-License-Identifier: MIT OR Apache-2.0
;;
;; Reference `eglot` configuration for `lilyls-server` (Emacs 29+, where `eglot` is built in).
;; LilyPond has no major mode bundled with Emacs; this defines a minimal one so `eglot` has
;; something to key its server-program association off. If you already use a dedicated
;; `lilypond-mode` package, associate `lilyls-server` with that mode instead of this stub.

(unless (fboundp 'lilypond-mode)
  (define-derived-mode lilypond-mode prog-mode "LilyPond"
    "A minimal major mode for LilyPond (`.ly`/`.ily`) files, for `eglot` association."
    (setq-local comment-start "%"))
  (add-to-list 'auto-mode-alist '("\\.ly\\'" . lilypond-mode))
  (add-to-list 'auto-mode-alist '("\\.ily\\'" . lilypond-mode)))

(with-eval-after-load 'eglot
  (add-to-list 'eglot-server-programs
               '(lilypond-mode . ("lilyls-server" "--log-file" "/tmp/lilyls-server.log"))))

;; Start automatically when opening a LilyPond file:
(add-hook 'lilypond-mode-hook 'eglot-ensure)
