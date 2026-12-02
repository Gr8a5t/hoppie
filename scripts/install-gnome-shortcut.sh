#!/usr/bin/env bash
set -euo pipefail

media_keys=org.gnome.settings-daemon.plugins.media-keys
shortcut_path=/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/hoppie-summon/
shortcut_schema="$media_keys.custom-keybinding:$shortcut_path"
shortcut_name='Summon Hoppie'
path_token="'$shortcut_path'"

fail() {
    printf '%s\n' "$*" >&2
    exit 1
}

remove=0
case ${1-} in
    --remove) remove=1 ;;
    -*) fail "Usage $0 [path-to-hoppie | --remove]" ;;
esac
(( $# <= 1 )) || fail "Usage $0 [path-to-hoppie | --remove]"

read_bindings() {
    local list token
    local pattern="^('([^'\\\\]|\\\\.)*'|\"([^\"\\\\]|\\\\.)*\")(, |$)"
    list=$(gsettings get "$media_keys" custom-keybindings)
    list=${list#@as }
    [[ $list == '['*']' ]] || fail 'Could not read the GNOME custom shortcut list.'
    list=${list:1:-1}
    bindings=()
    installed=0
    while [[ -n $list ]]; do
        [[ $list =~ $pattern ]] || fail 'Could not read the GNOME custom shortcut list.'
        token=${BASH_REMATCH[1]}
        list=${list:${#BASH_REMATCH[0]}}
        if [[ $token == "$path_token" ]]; then
            installed=1
            if (( remove )); then
                continue
            fi
        fi
        bindings+=("$token")
    done
    if (( installed )) && [[ $(gsettings get "$shortcut_schema" name) != "'$shortcut_name'" ]]; then
        fail 'Another GNOME custom shortcut uses the Hoppie settings path.'
    fi
}

variant_string() {
    local value=${1//\\/\\\\}
    value=${value//\"/\\\"}
    value=${value//$'\n'/\\n}
    value=${value//$'\r'/\\r}
    value=${value//$'\t'/\\t}
    printf '"%s"' "$value"
}

read_bindings
if (( remove )); then
    if (( ! installed )); then
        printf 'The Hoppie GNOME shortcut is already absent.\n'
        exit 0
    fi
    printf 'Remove the %s custom shortcut from GNOME.\n' "$shortcut_name"
else
    candidate=${1-}
    if [[ -z $candidate ]]; then
        candidate=$(command -v hoppie || true)
        candidate=${candidate:-"$(dirname -- "${BASH_SOURCE[0]}")/../src-tauri/target/debug/hoppie"}
    fi
    binary=$(realpath -e -- "$candidate") && [[ -f $binary && -x $binary ]] \
        || fail 'Pass the path to an executable Hoppie binary.'

    hotkey=$("$binary" --print-default-hotkey)
    [[ -n $hotkey ]] || fail 'The Hoppie binary did not report a default hotkey.'
    IFS=+ read -r -a parts <<< "${hotkey//[[:space:]]/}"
    key=${parts[-1]}
    [[ -n $key ]] || fail "The shortcut has no key in $hotkey."
    accelerator=
    for modifier in "${parts[@]:0:${#parts[@]}-1}"; do
        case ${modifier,,} in
            ctrl|control|cmdorctrl|commandorcontrol) accelerator+='<Control>' ;;
            alt|option) accelerator+='<Alt>' ;;
            shift) accelerator+='<Shift>' ;;
            super|meta|cmd|command) accelerator+='<Super>' ;;
            *) fail "Unsupported GNOME shortcut modifier $modifier." ;;
        esac
    done
    case $key in
        [A-Z]|[Ss]pace) key=${key,,} ;;
        [Aa]rrow*) key=${key:5} ;;
        [Ee]nter) key=Return ;;
    esac
    accelerator+=$key

    command_path=$binary
    if [[ $binary == *[!a-zA-Z0-9_./-]* ]]; then
        command_path="'${binary//\'/\'\\\'\'}'"
    fi
    summon_command="$command_path --summon"
    printf 'Bind %s in GNOME to run %s.\n' "$hotkey" "$summon_command"
fi

printf 'Apply this change? [y/N]\n'
if ! read -r answer || [[ ${answer,,} != y && ${answer,,} != yes ]]; then
    printf 'Cancelled.\n'
    exit 0
fi

# Read again to include shortcuts added while the prompt was open.
read_bindings
if (( remove )); then
    if (( installed )); then
        updated=$(IFS=,; printf '[%s]' "${bindings[*]}")
        gsettings set "$media_keys" custom-keybindings "$updated"
        for key in name binding command; do
            gsettings reset "$shortcut_schema" "$key"
        done
    fi
    printf 'Removed the Hoppie GNOME shortcut.\n'
else
    gsettings set "$shortcut_schema" name "$(variant_string "$shortcut_name")"
    gsettings set "$shortcut_schema" binding "$(variant_string "$accelerator")"
    gsettings set "$shortcut_schema" command "$(variant_string "$summon_command")"
    if (( ! installed )); then
        bindings+=("$path_token")
        updated=$(IFS=,; printf '[%s]' "${bindings[*]}")
        gsettings set "$media_keys" custom-keybindings "$updated"
    fi
    printf 'Installed the Hoppie GNOME shortcut for %s.\n' "$hotkey"
fi
