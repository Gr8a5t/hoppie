#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C

pids=$(pgrep -x 'hoppie|WebKit.*') || {
    status=$?
    (( status == 1 )) || exit "$status"
}

for pid in $pids; do
    proc="/proc/$pid"
    { IFS= read -r name < "$proc/comm"; } 2>/dev/null || continue

    # Linux can truncate comm to 15 bytes. Recover the full WebKit helper name.
    if [[ $name == WebKit* ]] && { IFS= read -r -d '' argv0 < "$proc/cmdline"; } 2>/dev/null; then
        executable=${argv0##*/}
        [[ $executable == WebKit* ]] && name=$executable
    fi

    if ! memory=$(awk '
        /^Rss:/ { rss = $2 }
        /^Pss:/ { pss = $2 }
        END {
            if (rss == "" || pss == "") exit 1
            printf "%s\t%s", rss, pss
        }
    ' "$proc/smaps_rollup" 2>/dev/null); then
        # RSS may still be readable when the kernel restricts access to PSS.
        rss=$(awk '/^VmRSS:/ { print $2 }' "$proc/status" 2>/dev/null) || rss=""
        [[ -d $proc ]] || continue
        memory="${rss:--}"$'\t-'
    fi
    printf '%s\t%s\t%s\n' "$pid" "$name" "$memory"
done | awk -F '\t' '
    function mb(kib) { return kib == "-" ? "n/a" : sprintf("%.2f", kib * 1024 / 1000000) }
    BEGIN {
        row = "%-8s %-24s %12s %12s\n"
        printf row, "PID", "Name", "RSS (MB)", "PSS (MB)"
    }
    {
        printf row, $1, $2, mb($3), mb($4)
        if ($3 == "-") missing_rss = 1; else rss += $3
        if ($4 == "-") missing_pss = 1; else pss += $4
    }
    END {
        printf row, "", "Total", mb(missing_rss ? "-" : rss+0), mb(missing_pss ? "-" : pss+0)
        if (!NR) print "No matching processes." > "/dev/stderr"
        if (missing_rss || missing_pss) {
            print "Incomplete measurement: some process memory figures could not be read." > "/dev/stderr"
            exit 1
        }
    }
'
