# Iskra's shell: the Rust tools at the prompt only. Functions and abbreviations are not passed to
# programs, so scripts, pacman and makepkg still get GNU coreutils from PATH (docs/LINUX-DESKTOP.md).
status is-interactive; or return

# uutils' coreutils as the plain names (Arch ships them as uu-ls, uu-cp, ...); not over fish's own
# builtins (echo, test, pwd, ...).
for f in /usr/bin/uu-*
    set -l name (string replace /usr/bin/uu- '' $f)
    builtin -q $name; or functions -q $name; or contains -- $name '['; and continue
    function $name --wraps $f --inherit-variable f
        $f $argv
    end
end

abbr -a ls eza
abbr -a ll 'eza -l --git'
abbr -a la 'eza -la --git'
abbr -a tree 'eza --tree'
abbr -a cat bat
abbr -a top btm
abbr -a hx helix

set -g fish_greeting
command -q zoxide; and zoxide init fish | source
command -q starship; and starship init fish | source
