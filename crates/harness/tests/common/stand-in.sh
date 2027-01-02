#!/bin/sh
# In place of LLVM's build and its programs, for the tests of `compile`. The name says which
# one this is. Everything is in the folder of the stand-in, which is the one of this file:
#
# builds    a line for each build that has begun
# hold      a build waits until this file has disappeared
# no-build  a build fails with this text
# errors    the compiler fails for the program with this text
# hold-program  the compiler waits for the program until this file has disappeared
# held      exists if it has waited
# library-errors  the same for the functions that programs can call
# killed-library  the compiler is killed for them
# killed-library-NAME  the same, only with the rule NAME
# no-link   the linker fails with this text
# hold-measured  as hold-program, but for the programs of a measurement
# hold-measured-NAME  the same, only with the rule NAME
# measuring exists if one has waited
# killed    the compiler of a measurement is killed
# killed-INDEX-LEVEL  the same, only for this program of a list
# killed-with/NAME-INDEX-LEVEL  the same with the rule NAME, as often as the number in the file
# killed-without/NAME-INDEX-LEVEL  the same without the rule NAME
# hold-without-NAME  as hold-measured, only without the rule NAME
# temporary the compiler of a measurement leaves a file with its arguments in TMPDIR
# crashed   the compiler of a measurement crashes after it has written this text
# internal-error  the compiler of a measurement ends with this text and 70, as Clang after an
#           internal error
# internal-error-INDEX-LEVEL  the same, only for this program of a list
# internal-error-library  the same for the functions that programs can call
# library-once-without-NAME  the same without the rule NAME, and only for the first function
# library-once  the same with any rules. The file library-first then has the name of the function.
# needs-first  the linker fails without the function in library-first
# library-lost-without-NAME  the function in library-first does not compile without the rule NAME
# limit-is-error, limit-is-no-error  exist if the compiler was called with and without the option
#           with which the limit of combining steps is an error
# program   what the linker makes
# with/NAME  the same if the program has the rule NAME. The first one counts, in the order of
#           the rules. With `-INDEX-LEVEL` after the name, only for this program of a list.
# with/NAME+NAME  the same if it has both rules. This comes before a single one.
# marked/FILE  the linker makes this instead of `program` or a file in `with`, if the compiler
#           had to write marks
# hold-shares, sharing, killed-shares, killed-shares-INDEX-LEVEL  as hold-measured, measuring,
#           killed and killed-INDEX-LEVEL, for the programs of the shares of the rules
# shared    a line for each file of these programs whose compiler has begun
# hold-shares-library  the same for the library functions of the shares
# shared-library  a line for each of these functions whose compiler has begun
#
# Tests call this thousands of times, and starting programs was most of their time. So it uses
# what the shell itself can do, also instead of `$(...)`, which starts a process too.
set -eu
place=$(realpath "$0")
place=${place%/*}

# Waits while the file hold-$1 is there, and adds its own file to the file $2.
hold() {
    if [ -e "$place/hold-$1" ]; then echo "$to" >>"$place/$2"; fi
    while [ -e "$place/hold-$1" ]; do sleep 0.02; done
}

# As if somebody killed the compiler, if the file $1 or the one for this program is there.
killed() {
    if [ -e "$place/$1" ] || [ -e "$place/$1-$which" ]; then kill -KILL $$; fi
}

# The same, as often as the number in the file $1.
killed_often() {
    if [ -e "$1" ] && [ "$(cat "$1")" -gt 0 ]; then
        echo $(($(cat "$1") - 1)) >"$1"
        kill -KILL $$
    fi
}

# Sets `found` to each NAME of the files $1NAME that is not a rule of the program.
without() {
    found=
    for file in "$place/$1"*; do
        if [ ! -e "$file" ]; then continue; fi
        name=${file#"$place/$1"}
        case "$spaced " in *" ${name%-[0-9]*-O?} "*) ;; *) found="$found $name" ;; esac
    done
}

# Sets `value` to the value after the last option $1.
after() {
    wanted=$1
    shift
    value=
    while [ $# -gt 0 ]; do
        if [ "$1" = "$wanted" ] && [ $# -gt 1 ]; then value=$2; fi
        shift
    done
}

# Ends as Clang after an internal error if the file $1 is there.
internal_error() {
    if [ -e "$place/$1" ]; then
        cat "$place/$1" >&2
        exit 70
    fi
}

case ${0##*/} in
build.sh)
    echo "$$" >>"$place/builds"
    while [ -e "$place/hold" ]; do sleep 0.02; done
    if [ -e "$place/no-build" ]; then
        cat "$place/no-build" >&2
        exit 1
    fi
    build=$2
    mkdir -p "$build/bin"
    ln -sf "$place/clang" "$place/ld.lld" "$build/bin"
    target=$(realpath "$1"/*)
    # The object has the fingerprint, as a real one.
    cp "$target/Trial/RuleTable.h" "$build/Rules.o"
    cat >"$build/compile_commands.json" <<JSON
[{ "directory": "$build", "command": "$place/library -c x -o Rules.o",
   "file": "$target/Rules.cpp", "output": "Rules.o" }]
JSON
    ;;
library)
    # The library is the text of the table.
    after -I "$@"
    from=$value/Rules.inc
    after -o "$@"
    cp "$from" "$value"
    ;;
clang)
    # Programs and library functions, for agents and for measurements, all need this option.
    case " $* " in
    *" -fomit-frame-pointer "*) ;;
    *)
        echo "-fomit-frame-pointer is missing" >&2
        exit 1
        ;;
    esac
    case "$* " in
    *-test-PostLegalizer-steps-error\ *) : >>"$place/limit-is-error" ;;
    *) : >>"$place/limit-is-no-error" ;;
    esac
    rules= used= level= marks=
    for option; do
        case $option in
        -*-test-used-rules=*) used=${option#*=} ;;
        -*-rules=*) rules=${option#*=} ;;
        -*-test-rule-marks) marks=' with marks' ;;
        -O?) level=$option ;;
        esac
    done
    # As if the program needed every rule. They are after `{"`, each in one table.
    lines=$(grep '^constexpr Rule ' "$rules" || true)
    names= spaced= before=
    # Splits them at each `"`, and `set -f` leaves a `*` or `[]` in them as it is.
    set -f
    IFS='"'
    for part in $lines; do
        case $before in
        *'{')
            names="$names$part
"
            spaced="$spaced $part"
            before=
            ;;
        *) before=$part ;;
        esac
    done
    unset IFS
    set +f
    after -o "$@"
    to=$value
    output=${to##*/}
    # INDEX-LEVEL, if the name begins with it.
    which=$output
    index=${output%%[!0-9]*}
    case $output in
    "$index"-O?*) if [ -n "$index" ]; then which=${output%"${output#"$index"-O?}"}; fi ;;
    esac
    case $to in
    */library-*)
        case $to in
        */shares/*)
            echo "$to" >>"$place/shared-library"
            while [ -e "$place/hold-shares-library" ]; do sleep 0.02; done
            ;;
        esac
        if [ -e "$place/killed-library" ]; then kill -KILL $$; fi
        # Only once.
        without killed-library-without-
        for name in $found; do
            if mv "$place/killed-library-without-$name" "$to.killed" 2>/dev/null; then kill -KILL $$; fi
        done
        for name in $names; do
            if [ -e "$place/killed-library-$name" ]; then kill -KILL $$; fi
        done
        internal_error internal-error-library
        if [ -e "$place/library-once" ] && mv "$place/library-once" "$to.once" 2>/dev/null; then
            echo "$output" >"$place/library-first"
            cat "$to.once" >&2
            exit 70
        fi
        without library-lost-without-
        if [ -n "$found" ] && [ "$(cat "$place/library-first" 2>/dev/null)" = "$output" ]; then
            echo "x.c:1:1: error: this is not supported" >&2
            exit 1
        fi
        without library-once-without-
        for name in $found; do
            # Only one of several compilers can take it away.
            if mv "$place/library-once-without-$name" "$to.once" 2>/dev/null; then
                cat "$to.once" >&2
                exit 70
            fi
        done
        if [ -e "$place/library-errors" ]; then
            cat "$place/library-errors" >&2
            exit 1
        fi
        ;;
    *)
        case $to in
        */measured/*)
            hold measured measuring
            if [ -e "$place/temporary" ]; then echo "$*" >"$TMPDIR/clang-$which"; fi
            for name in $names; do
                hold "measured-$name" measuring
                killed_often "$place/killed-with/$name-$which"
            done
            without hold-without-
            for name in $found; do hold "without-$name" measuring; done
            without killed-without/
            for name in $found; do
                case $name in *-"$which") killed_often "$place/killed-without/$name" ;; esac
            done
            killed killed
            if [ -e "$place/crashed" ]; then
                cat "$place/crashed" >&2
                ulimit -c 0
                kill -SEGV $$
            fi
            internal_error internal-error
            internal_error "internal-error-$which"
            ;;
        */shares/*)
            echo "$to" >>"$place/shared"
            hold shares sharing
            killed killed-shares
            ;;
        esac
        while [ -e "$place/hold-program" ]; do
            touch "$place/held"
            sleep 0.02
        done
        if [ -e "$place/errors" ]; then
            cat "$place/errors" >&2
            exit 1
        fi
        ;;
    esac
    if [ -n "$used" ]; then
        # At once, because several compilers write into it.
        printf '%s' "$names" >>"$used"
    fi
    # LLVM writes a comment after each label.
    {
        printf '# rules:%s\n' "${spaced:- }"
        printf '# compiled%s\n' "$marks"
        printf '\t.type\tmain,@function\nmain: # @main\n'
        for name in $names; do printf '\t%s\n' "$name"; done
        printf '.Lfunc_end0:\n\t.type\thelper,@function\nhelper: # @helper\n\t%s\n.Lfunc_end1:\n' "$level"
    } >"$to"
    ;;
ld.lld)
    if [ -e "$place/no-link" ]; then
        cat "$place/no-link" >&2
        exit 1
    fi
    if [ -e "$place/needs-first" ]; then
        case "$* " in
        *"/$(cat "$place/library-first") "*) ;;
        *)
            echo "ld.lld: error: undefined symbol: first" >&2
            exit 1
            ;;
        esac
    fi
    # The functions of the library must come from the compiler with the same rules, and with
    # marks if the program has them.
    rules= marks=
    for option; do
        case $option in
        *.o)
            # The compiler above writes them into the first two lines. Without the file, `sed`
            # says so and ends with 2.
            [ -e "$option" ] || sed -n p "$option"
            { IFS= read -r own && IFS= read -r compiled; } <"$option"
            own=${own#"# rules:"}
            if [ -n "$rules" ] && [ "$own" != "$rules" ]; then
                echo "$option was compiled with other rules" >&2
                exit 1
            fi
            rules=$own
            own=${compiled#"# "}
            if [ -n "$marks" ] && [ "$own" != "$marks" ]; then
                echo "only some of the files were compiled with marks" >&2
                exit 1
            fi
            marks=$own
            ;;
        esac
    done
    after -o "$@"
    to=$value
    from=$place/program
    if [ -e "$place/with" ]; then
        which=${to##*/}
        which=${which%-linked.elf}
        for file in "$place/with"/*+*; do
            both=${file##*/}
            case " $rules " in *" ${both%+*} "*) ;; *) continue ;; esac
            case " $rules " in *" ${both#*+} "*) from=$file; break ;; esac
        done
        for name in $rules; do
            if [ "$from" != "$place/program" ]; then break; fi
            for file in "$name-$which" "$name"; do
                if [ -e "$place/with/$file" ]; then from=$place/with/$file; break 2; fi
            done
        done
    fi
    if [ "$marks" = "compiled with marks" ] && [ -e "$place/marked/${from#"$place/"}" ]; then
        from=$place/marked/${from#"$place/"}
    fi
    cp "$from" "$to"
    ;;
esac
