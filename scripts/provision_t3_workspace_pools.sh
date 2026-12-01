#!/usr/bin/env bash
# Provision the XFS project-quota fixture that scoped T3 Worker-workspace tests
# consume (Story 26.4). Defensive test/CI commissioning only: it grants MAOS
# and Podman nothing. No setuid/privileged helper is installed anywhere; the
# only privileged act is this script, run once as root by the runner owner.
#
# Usage (root; <TEST_USER> is the non-root account that will run the tests):
#
#   provision_t3_workspace_pools.sh ci-image    --runner-temp DIR --test-user USER
#                                               [--pools N] [--image-size SIZE]
#   provision_t3_workspace_pools.sh local-mount --mount DIR --test-user USER
#                                               [--pools N]
#   provision_t3_workspace_pools.sh verify      --mount DIR --test-user USER
#                                               [--pools N]
#
#   ci-image     Creates a brand-new sparse image <DIR>/maos-t3-quota/image.xfs
#                (refuses if <DIR>/maos-t3-quota already exists), attaches a
#                new loop device, runs mkfs.xfs on THAT loop device only, and
#                mounts it at <DIR>/maos-t3-quota/mnt with prjquota,nosuid,
#                nodev. This is the ONLY mode that formats anything, and only
#                an image this invocation just created. On failure it detaches
#                and removes only what this invocation created. There is no
#                teardown on success: the job runner is disposable.
#   local-mount  Uses an operator-provided, already-mounted, disposable XFS
#                filesystem at --mount (never formats, never remounts). It
#                must be a dedicated mountpoint (not "/"), mounted prjquota
#                with nosuid,nodev, root-owned, carrying the root-owned marker
#                file `.maos-t3-disposable-quota` whose content is exactly
#                `maos-t3-disposable-quota-fs v1`, and otherwise empty (only
#                lost+found allowed). Anything else is refused, never wiped.
#   verify       Re-reads an existing fixture under --mount (the live kernel
#                limits, ownership, modes, inventories) without changing it.
#
# Both provisioning modes refuse an occupied mount (existing base/ or scratch/):
# re-running is a hard failure, never a wipe or a repair.
#
# Layout under the filesystem root MNT (all of MNT is root-trusted; MAOS and
# the test account can only write where listed):
#   MNT/base/                               root 0755
#   MNT/base/claims/                        TEST_USER 0700 (create_new reservations)
#   MNT/base/pools/<pool>/                  TEST_USER 0700, <pool> = 0001..N and
#                                           exactly one extra pool `dense`
#   MNT/base/pools/<pool>/quota-inventory   root:root 0444, published only after
#                                           live hard limits + zero soft limits
#                                           were read back from the kernel
#   MNT/base/pools/<pool>/slots/            TEST_USER 0700
#   MNT/base/pools/<pool>/slots/<slot>/     TEST_USER 0700, <slot> = 01..08
#                                           (01..64 in `dense`), preset project
#                                           ID + PROJINHERIT, hard 1 MiB / 64
#                                           inodes, soft 0 (same per slot)
#   MNT/scratch/                            TEST_USER 0700, same filesystem,
#                                           independent auditor scratch dir
# Project IDs: numeric pool p, slot s = 100000 + (p-1)*8 + (s-1); `dense` slot s
# = 100000 + N*8 + (s-1). Unique across the filesystem.
#
# stdout (only on success) is exactly two lines, safe to append to GITHUB_ENV:
#   MAOS_TEST_QUOTA_POOLS=<MNT/base>
#   MAOS_TEST_QUOTA_BASE=<MNT/scratch>
# All diagnostics go to stderr. The per-run limit the tests request is
# MAOS_WORKER_WORKSPACE_LIMIT_BYTES=1048576 (set by the test harness, not here).

set -euo pipefail
export LC_ALL=C PATH=/usr/sbin:/usr/bin:/sbin:/bin

readonly MARKER_NAME=.maos-t3-disposable-quota
readonly MARKER_TEXT='maos-t3-disposable-quota-fs v1'
readonly SLOTS_PER_POOL=8
readonly HARD_BYTES=1048576
readonly HARD_KIB=1024
readonly DENSE_SLOTS=64
readonly HARD_INODES=64
readonly PROJECT_BASE=100000
readonly MIN_POOLS=128
readonly MAX_POOLS=1024
readonly MIN_IMAGE_MIB=512
readonly HEADROOM_BYTES=$((80 * 1024 * 1024)) # >= 64 MiB reserve + 1 MiB limit + slack

die() { echo "provision_t3_workspace_pools: $*" >&2; exit 1; }
note() { echo "provision_t3_workspace_pools: $*" >&2; }

usage() { sed -n '2,/^set -euo/p' "$0" | sed '$d' | sed 's/^# \{0,1\}//' >&2; exit 2; }

# ---------------------------------------------------------------- arguments
(($# >= 1)) || usage
mode=$1; shift
runner_temp= mount_dir= test_user= pools=$MIN_POOLS image_mib=768
while (($#)); do
    (($# >= 2)) || die "option $1 needs a value"
    case $1 in
        --runner-temp) runner_temp=$2 ;;
        --mount) mount_dir=$2 ;;
        --test-user) test_user=$2 ;;
        --pools) pools=$2 ;;
        --image-size) image_mib=${2%[mM]} ;;
        *) die "unknown option $1" ;;
    esac
    shift 2
done
case $mode in ci-image | local-mount | verify) ;; *) usage ;; esac

[[ $EUID == 0 ]] || die "must run as root (commissioning only); got uid $EUID"
[[ -n $test_user ]] || die "--test-user is required"
test_uid=$(id -u -- "$test_user" 2>/dev/null) || die "unknown test user $test_user"
test_gid=$(id -g -- "$test_user")
((test_uid != 0)) || die "--test-user must not be root"
[[ $pools =~ ^[0-9]+$ ]] && ((pools >= MIN_POOLS && pools <= MAX_POOLS)) \
    || die "--pools must be an integer in $MIN_POOLS..$MAX_POOLS"
[[ $image_mib =~ ^[0-9]+$ ]] && ((image_mib >= MIN_IMAGE_MIB)) \
    || die "--image-size must be >= ${MIN_IMAGE_MIB}M (decimal MiB, optional M suffix)"

for tool in xfs_quota lsattr stat findmnt mountpoint awk install diff runuser; do
    command -v "$tool" >/dev/null || die "required tool not found: $tool"
done

# Pools are 0001..N (8 slots each) plus exactly one extra pool, `dense`
# (64 slots), for harnesses needing more than 8 Workers on one home.
pool_name() { if [[ $1 == dense ]]; then echo dense; else printf '%04d' "$1"; fi; }
slot_name() { printf '%02d' "$1"; }
pool_slots() { if [[ $1 == dense ]]; then echo "$DENSE_SLOTS"; else echo "$SLOTS_PER_POOL"; fi; }
pool_list() { seq 1 "$pools"; echo dense; }
TOTAL_SLOTS=$((pools * SLOTS_PER_POOL + DENSE_SLOTS))
project_id() { # <pool> <slot>: dense IDs follow all numeric-pool IDs
    if [[ $1 == dense ]]; then echo $((PROJECT_BASE + pools * SLOTS_PER_POOL + $2 - 1))
    else echo $((PROJECT_BASE + ($1 - 1) * SLOTS_PER_POOL + $2 - 1)); fi
}

# ------------------------------------------------- runner-temp trust chain
# ci-image creates and mounts under --runner-temp as root, so every existing
# path component from / down to it must be writable only by trusted actors
# (root or the explicit test user). Shared or writable ancestors (e.g. /tmp,
# sticky or not) are never accepted. A normal /home/<user>/work/_temp, with
# root-owned or test-user-owned 0755 ancestors, passes. No path is created or
# modified here; stale or hostile paths are diagnosed and refused.
check_runner_temp_chain() { # <runner-temp>
    local path=$1 rest cur= comp info kind uid mode
    [[ $path == /* && $path != / ]] || die "--runner-temp must be an absolute path other than /: $path"
    [[ $path != *//* && $path != */ ]] \
        || die "--runner-temp is not canonical (empty component or trailing slash): $path"
    info=$(stat -c '%F|%u|%a' -- /) || die "cannot stat / (ancestor of --runner-temp $path)"
    IFS='|' read -r kind uid mode <<<"$info"
    [[ $kind == directory && $uid == 0 ]] && (( (8#$mode & 8#022) == 0 )) \
        || die "/ is not a trusted root-owned directory (owner $uid, mode $mode)"
    rest=${path#/}
    while [[ -n $rest ]]; do
        comp=${rest%%/*}
        if [[ $rest == */* ]]; then rest=${rest#*/}; else rest=; fi
        [[ $comp != . && $comp != .. ]] \
            || die "--runner-temp is not canonical ('$comp' component): $path"
        cur=$cur/$comp
        info=$(stat -c '%F|%u|%a' -- "$cur" 2>/dev/null) \
            || die "cannot stat $cur (stale or missing path component of --runner-temp $path)"
        IFS='|' read -r kind uid mode <<<"$info"
        [[ $kind != 'symbolic link' ]] || die "$cur is a symlink; refusing --runner-temp $path"
        [[ $kind == directory ]] || die "$cur is not a directory ($kind); refusing --runner-temp $path"
        [[ $uid == 0 || $uid == "$test_uid" ]] \
            || die "$cur is owned by untrusted uid $uid (trusted: 0 or $test_uid); refusing --runner-temp $path"
        (( (8#$mode & 8#022) == 0 )) \
            || die "$cur is group/other writable (mode $mode); shared or writable ancestors are not accepted"
    done
    [[ $uid == "$test_uid" ]] || die "--runner-temp $path must be owned by the test user (uid $test_uid), got uid $uid"
    (( (8#$mode & 8#022) == 0 )) || die "--runner-temp $path must be private to the test user (mode $mode)"
    [[ $(realpath -e -- "$path") == "$path" ]] || die "--runner-temp $path does not resolve to itself"
}

# ---------------------------------------------------------------- preflight
# Verifies MNT is a dedicated XFS mount with enforced prjquota, nosuid, nodev.
check_mount() {
    local mnt=$1 line source fstype options
    [[ $mnt == /* && $mnt != / ]] || die "mount path must be absolute and not /: $mnt"
    [[ ! -L $mnt && -d $mnt ]] || die "mount path is not a real directory: $mnt"
    mountpoint -q -- "$mnt" || die "$mnt is not a mountpoint"
    line=$(findmnt -n -o SOURCE,FSTYPE,OPTIONS --target "$mnt") || die "findmnt failed for $mnt"
    read -r source fstype options <<<"$line"
    [[ $(findmnt -n -o TARGET --target "$mnt") == "$mnt" ]] \
        || die "$mnt is not itself the mount target (nested path?)"
    [[ $fstype == xfs ]] || die "$mnt is $fstype, expected xfs"
    local opts=",$options,"
    [[ $opts == *,prjquota,* || $opts == *,pquota,* ]] || die "$mnt lacks the prjquota mount option ($options)"
    [[ $opts != *,pqnoenforce,* ]] || die "$mnt is mounted pqnoenforce: quota is not enforced"
    [[ $opts == *,nosuid,* ]] || die "$mnt lacks nosuid ($options)"
    [[ $opts == *,nodev,* ]] || die "$mnt lacks nodev ($options)"
    [[ $opts == *,rw,* ]] || die "$mnt is not mounted read-write ($options)"
    [[ $mnt =~ ^/[a-zA-Z0-9._/-]+$ ]] || die "mount path contains characters unsupported by xfs_quota: $mnt"
    xfs_quota -x -c 'state -p' "$mnt" 2>&1 | awk '
        /Accounting:/ { acct = ($2 == "ON") }
        /Enforcement:/ { enf = ($2 == "ON") }
        END { exit !(acct && enf) }' \
        || die "xfs_quota reports project accounting/enforcement not ON at $mnt"
    [[ $(stat -c %u -- "$mnt") == 0 ]] || die "$mnt must be root-owned"
    local mode
    mode=$(stat -c %a -- "$mnt")
    (( (8#$mode & 8#022) == 0 )) || die "$mnt must not be group/other writable (mode $mode)"
}

check_headroom() {
    local mnt=$1 avail
    avail=$(stat -f -c '%a*%S' -- "$mnt")
    avail=$((avail))
    ((avail >= HEADROOM_BYTES)) \
        || die "insufficient headroom at $mnt: ${avail} bytes available, need >= ${HEADROOM_BYTES} (64 MiB reserve + limit + slack)"
}

# ------------------------------------------------------------------ layout
expected_inventory() { # <pool: 1..N | dense>
    local p=$1 s
    echo 'maos-worker-workspace-quota v1'
    for ((s = 1; s <= $(pool_slots "$p"); s++)); do
        printf 'slot %s project=%s bytes=%s inodes=%s\n' \
            "$(slot_name "$s")" "$(project_id "$p" "$s")" "$HARD_BYTES" "$HARD_INODES"
    done
}

provision_layout() { # <mnt>
    local mnt=$1 base=$1/base p s pdir
    install -d -o root -g root -m 0755 "$base" "$base/pools" "$base/.stage"
    chmod 0700 "$base/.stage"
    install -d -o "$test_uid" -g "$test_gid" -m 0700 "$base/claims" "$mnt/scratch"
    for p in $(pool_list); do
        pdir=$base/pools/$(pool_name "$p")
        install -d -o "$test_uid" -g "$test_gid" -m 0700 "$pdir" "$pdir/slots"
        for ((s = 1; s <= $(pool_slots "$p"); s++)); do
            local slot=$pdir/slots/$(slot_name "$s") id
            id=$(project_id "$p" "$s")
            install -d -o "$test_uid" -g "$test_gid" -m 0700 "$slot"
            # Issue one tree assignment per process: xfs_quota retains -p
            # paths across repeated project commands in the same process.
            xfs_quota -x -c "project -s -p $slot $id" \
                -c "limit -p bsoft=0 bhard=${HARD_KIB}k isoft=0 ihard=$HARD_INODES $id" \
                "$mnt" >/dev/null || die "xfs_quota failed to preset slot $slot"
        done
    done
}

# Read the kernel's administrative view; statfs alone would hide a nonzero
# soft limit in its grace period. Every expected project must appear exactly
# once with hard 1 MiB / 64 inodes and soft 0/0; any other nonzero project is
# refused.
verify_live_limits() { # <mnt>
    local mnt=$1 report
    report=$(mktemp)
    xfs_quota -x -c 'report -p -b -i -N -n' "$mnt" >"$report" \
        || { rm -f -- "$report"; die "xfs_quota report failed at $mnt"; }
    awk -v base="$PROJECT_BASE" -v n="$TOTAL_SLOTS" \
        -v kib="$HARD_KIB" -v ino="$HARD_INODES" '
        $1 ~ /^#[0-9]+$/ {
            id = substr($1, 2) + 0
            if (id == 0) next
            if (id < base || id >= base + n) { print "unexpected project " id > "/dev/stderr"; bad = 1; next }
            seen[id]++
            if (!($3 == 0 && $4 == kib && $8 == 0 && $9 == ino)) {
                print "project " id ": soft/hard mismatch (blocks " $3 "/" $4 ", inodes " $8 "/" $9 ")" > "/dev/stderr"
                bad = 1
            }
        }
        END {
            for (i = base; i < base + n; i++)
                if (seen[i] != 1) { print "project " i " seen " seen[i] + 0 " times" > "/dev/stderr"; bad = 1; break }
            exit bad
        }' "$report" || { rm -f -- "$report"; die "unverified XFS hard/soft limits (see above)"; }
    rm -f -- "$report"
}

verify_slot_attrs() { # <mnt>
    local mnt=$1 p s out
    for p in $(pool_list); do
        local sdir=$mnt/base/pools/$(pool_name "$p")/slots
        out=$(lsattr -pd -- "$sdir"/* ) || die "lsattr failed under $sdir"
        for ((s = 1; s <= $(pool_slots "$p"); s++)); do
            awk -v id="$(project_id "$p" "$s")" -v path="$sdir/$(slot_name "$s")" '
                $3 == path { n++; ok = ($1 == id && $2 ~ /P/) }
                END { exit !(n == 1 && ok) }' <<<"$out" \
                || die "slot $sdir/$(slot_name "$s") lacks project $(project_id "$p" "$s") + PROJINHERIT"
        done
    done
}

verify_tree() { # <mnt>: ownership, modes, inventories
    local mnt=$1 base=$1/base p s got
    got=$(stat -c '%u:%g %a %F' -- "$base")
    [[ $got == '0:0 755 directory' ]] || die "$base: expected root 0755 directory, got $got"
    got=$(stat -c '%u %a %F' -- "$base/claims")
    [[ $got == "$test_uid 700 directory" ]] || die "$base/claims: expected uid $test_uid 0700, got $got"
    got=$(stat -c '%u %a %F' -- "$mnt/scratch")
    [[ $got == "$test_uid 700 directory" ]] || die "$mnt/scratch: expected uid $test_uid 0700, got $got"
    got=$(stat -c '%u:%g %a %F' -- "$base/pools")
    [[ $got == '0:0 755 directory' ]] || die "$base/pools: expected root 0755 directory, got $got"
    [[ $(find "$base/pools" -mindepth 1 -maxdepth 1 | wc -l) == "$((pools + 1))" ]] \
        || die "$base/pools must hold exactly $pools numeric pools plus dense"
    for p in $(pool_list); do
        local pdir=$base/pools/$(pool_name "$p") n
        n=$(pool_slots "$p")
        for d in "$pdir" "$pdir/slots"; do
            got=$(stat -c '%u %a %F' -- "$d")
            [[ $got == "$test_uid 700 directory" ]] || die "$d: expected uid $test_uid 0700, got $got"
        done
        [[ $(find "$pdir" -mindepth 1 -maxdepth 1 | wc -l) == 2 ]] \
            || die "$pdir must hold exactly quota-inventory and slots"
        [[ $(find "$pdir/slots" -mindepth 1 -maxdepth 1 | wc -l) == "$n" ]] \
            || die "$pdir/slots must hold exactly $n slots"
        got=$(stat -c '%u:%g %a %F' -- "$pdir/quota-inventory")
        [[ $got == '0:0 444 regular file' ]] || die "$pdir/quota-inventory: expected root 0444 file, got $got"
        diff -q <(expected_inventory "$p") "$pdir/quota-inventory" >/dev/null \
            || die "$pdir/quota-inventory differs from the provisioned limits"
        for ((s = 1; s <= n; s++)); do
            got=$(stat -c '%u %a %F' -- "$pdir/slots/$(slot_name "$s")")
            [[ $got == "$test_uid 700 directory" ]] \
                || die "$pdir/slots/$(slot_name "$s"): expected uid $test_uid 0700, got $got"
            [[ -z $(ls -A -- "$pdir/slots/$(slot_name "$s")") ]] || die "$pdir/slots/$(slot_name "$s") is not empty"
        done
    done
}

publish_inventories() { # <mnt>: only after verify_live_limits + verify_slot_attrs
    local mnt=$1 base=$1/base p stage=$1/base/.stage
    for p in $(pool_list); do
        expected_inventory "$p" >"$stage/inv"
        install -o root -g root -m 0444 "$stage/inv" "$stage/quota-inventory"
        mv -T -- "$stage/quota-inventory" "$base/pools/$(pool_name "$p")/quota-inventory"
        rm -f -- "$stage/inv"
    done
    rmdir -- "$stage"
}

final_attestation() { # <mnt>
    local mnt=$1
    verify_tree "$mnt"
    verify_live_limits "$mnt"
    verify_slot_attrs "$mnt"
    check_headroom "$mnt"
    runuser -u "$test_user" -- test -r "$mnt/base/pools/0001/quota-inventory" &&
        runuser -u "$test_user" -- test -w "$mnt/base/claims" &&
        runuser -u "$test_user" -- test -w "$mnt/scratch" \
        || die "$test_user cannot reach the quota inventory, claim directory or scratch at $mnt"
    note "attested: $pools pools x $SLOTS_PER_POOL slots + pool dense x $DENSE_SLOTS slots, hard ${HARD_BYTES} bytes / ${HARD_INODES} inodes, soft 0, project IDs ${PROJECT_BASE}..$((PROJECT_BASE + TOTAL_SLOTS - 1)), $(stat -f -c 'available=%a blocks of %S' -- "$mnt")"
    printf 'MAOS_TEST_QUOTA_POOLS=%s\nMAOS_TEST_QUOTA_BASE=%s\n' "$mnt/base" "$mnt/scratch"
}

provision() { # <mnt>: refuses occupied filesystem
    local mnt=$1
    [[ ! -e $mnt/base && ! -e $mnt/scratch ]] || die "$mnt is occupied (base/ or scratch/ exists); refusing to reuse or wipe"
    check_headroom "$mnt"
    provision_layout "$mnt"
    verify_live_limits "$mnt"
    verify_slot_attrs "$mnt"
    publish_inventories "$mnt"
    final_attestation "$mnt"
}

# -------------------------------------------------------------------- modes
case $mode in
verify)
    [[ -n $mount_dir ]] || die "verify needs --mount"
    check_mount "$mount_dir"
    final_attestation "$mount_dir"
    ;;

local-mount)
    [[ -n $mount_dir ]] || die "local-mount needs --mount"
    check_mount "$mount_dir"
    [[ -f $mount_dir/$MARKER_NAME && ! -L $mount_dir/$MARKER_NAME ]] \
        || die "$mount_dir lacks the disposable-filesystem marker $MARKER_NAME"
    [[ $(stat -c %u:%g -- "$mount_dir/$MARKER_NAME") == 0:0 ]] \
        && (( (8#$(stat -c %a -- "$mount_dir/$MARKER_NAME") & 8#022) == 0 )) \
        || die "$MARKER_NAME must be root-owned and not group/other writable"
    [[ $(<"$mount_dir/$MARKER_NAME") == "$MARKER_TEXT" ]] || die "$MARKER_NAME content is not '$MARKER_TEXT'"
    extra=$(find "$mount_dir" -mindepth 1 -maxdepth 1 ! -name lost+found ! -name "$MARKER_NAME" -print -quit)
    [[ -z $extra ]] || die "$mount_dir is occupied ($extra); refusing to reuse or wipe"
    provision "$mount_dir"
    ;;

ci-image)
    [[ -n $runner_temp ]] || die "ci-image needs --runner-temp"
    check_runner_temp_chain "$runner_temp"
    for tool in losetup mkfs.xfs mount umount truncate; do
        command -v "$tool" >/dev/null || die "required tool not found: $tool"
    done
    job=$runner_temp/maos-t3-quota
    [[ ! -e $job && ! -L $job ]] || die "$job already exists; refusing to reuse (per-job image only)"
    created_job= loop= mounted=
    cleanup() {
        local rc=$?
        if ((rc != 0)); then
            [[ -n $mounted ]] && umount -- "$job/mnt" 2>/dev/null || true
            [[ -n $loop ]] && losetup -d "$loop" 2>/dev/null || true
            [[ -n $created_job ]] && rm -rf --one-file-system -- "$job"
        fi
        exit "$rc"
    }
    trap cleanup EXIT
    mkdir -- "$job" # fails if it exists; from here on only this run's own tree is touched
    created_job=1
    chmod 0755 "$job"
    mkdir -- "$job/mnt"
    ( set -C; : >"$job/image.xfs" ) || die "image.xfs already exists"
    [[ -f $job/image.xfs && ! -L $job/image.xfs ]] || die "image.xfs is not a new regular file"
    truncate -s "${image_mib}M" -- "$job/image.xfs"
    loop=$(losetup --find --show -- "$job/image.xfs") || die "losetup failed (loop device unavailable?)"
    [[ $(losetup -n -O BACK-FILE "$loop") == "$job/image.xfs" ]] || die "$loop is not backed by our new image"
    # mkfs.xfs without -f refuses any device carrying an existing signature.
    mkfs.xfs -q -m crc=1 "$loop" >&2 || die "mkfs.xfs refused $loop"
    mount -t xfs -o prjquota,nosuid,nodev "$loop" "$job/mnt" || die "mount of $loop failed"
    mounted=1
    [[ $(findmnt -n -o SOURCE --target "$job/mnt") == "$loop" ]] || die "$job/mnt is not backed by $loop"
    chown root:root "$job/mnt"; chmod 0755 "$job/mnt"
    check_mount "$job/mnt"
    provision "$job/mnt"
    ;;
esac
