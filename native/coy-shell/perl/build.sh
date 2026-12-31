#!/usr/bin/env bash
# Builds the perl of Coy's shell for Windows, on Linux: one program without a DLL, and the modules that scripts use most.
#
#   build.sh <perl-5.42.2.tar.xz> <folder of the shell>
#
# Perl builds itself with a small perl of its own, so the same release is built twice. `host` is an ordinary build for this computer: it
# makes the generators, the modules, the tables of Unicode and the C code of the extensions. `src` has Coy's changes (perl.patch), gets its
# configuration from Perl's own templates for Windows, and is compiled with MinGW-w64. Nothing that was compiled in `host` goes into it.
#
# The archive, this folder and a MinGW-w64 with POSIX threads are all it takes: Perl's licence asks that whoever passes on a changed perl
# passes on its source as well, and that is these files (docs/adr/0054).
set -euo pipefail
umask 022
[[ $# == 2 ]] || { sed -n '2,4p' "$0" >&2; exit 2; }
HERE=$(dirname "$(realpath "$0")")
ARCHIVE=$(realpath "$1")
OUT=$(realpath -m "$2")

export LC_ALL=C TZ=UTC SOURCE_DATE_EPOCH=1768694400 PERL_HASH_SEED=0 PERL_PERTURB_KEYS=0
unset PERL5OPT PERL5LIB PERLLIB PERLIO MAKEFLAGS MFLAGS CFLAGS LDFLAGS CPPFLAGS CDPATH
WORK=$(mktemp -d)
# A build of perl writes thousands of lines. Only the end of a step that failed is of use.
ended() {
  local status=$?
  if [[ $status != 0 && -f $WORK/log ]]; then tail -n 70 "$WORK/log" >&2; fi
  rm -rf -- "${WORK:?}"
}
trap ended EXIT
export WORK HOST=$WORK/host JOBS
JOBS=$(nproc)
cd "$WORK"

for tree in host src; do
  mkdir "$tree"
  tar --no-same-owner -xJf "$ARCHIVE" --strip-components=1 -C "$tree"
  chmod -R u+w "$tree"
done
patch -d src --batch --fuzz=0 -p1 <"$HERE/perl.patch"

(
  cd "$HOST"
  sh Configure -des -Dprefix=/nonexistent -Doptimize=-O0 -Dman1dir=none -Dman3dir=none -Dcc=gcc
  make -j"$JOBS" miniperl
  make -j"$JOBS"
) >"$WORK/log" 2>&1

cd src
export CC=x86_64-w64-mingw32-gcc-posix
FLAGS='-DWIN32 -DWIN64 -DMULTIPLICITY -DPERL_IMPLICIT_SYS -DWIN32_NO_REGISTRY -D__USE_MINGW_ANSI_STDIO=1'
export FLAGS="$FLAGS -fwrapv -fno-strict-aliasing -mms-bitfields"
LIBS='-lmoldname -lkernel32 -luser32 -lgdi32 -lwinspool -lcomdlg32 -ladvapi32 -lshell32 -lole32 -loleaut32 -lnetapi32 -luuid -lws2_32'
LIBS="$LIBS -lmpr -lwinmm -lversion -lodbc32 -lodbccp32 -lcomctl32 -luserenv -lwinhttp"

# The extensions written in C that are linked into the program.
EXTENSIONS=(
  cpan/{Compress-Raw-Bzip2,Compress-Raw-Zlib,Digest-MD5,Digest-SHA,MIME-Base64,Math-BigInt-FastCalc,Scalar-List-Utils,Socket,Time-Piece}
  cpan/{Encode,Encode/Byte,Encode/CN,Encode/EBCDIC,Encode/JP,Encode/KR,Encode/Symbol,Encode/TW,Encode/Unicode}
  dist/{Data-Dumper,IO,PathTools,Storable,Time-HiRes,Unicode-Normalize}
  ext/{Fcntl,File-DosGlob,File-Glob,Hash-Util,Hash-Util-FieldHash,POSIX,PerlIO-encoding,PerlIO-via,Sys-Hostname,attributes,mro,re}
)
# What `perl -V` names as extensions without C.
PLAIN='AutoLoader Carp Digest Env Errno Exporter File/Find File/Path File/Temp FindBin Getopt/Long IO/Compress IO/Socket/IP IO/Zlib
IPC/Open3 JSON/PP Math/BigInt Math/Complex Memoize PerlIO/scalar PerlIO/via/QuotedPrint Term/ANSIColor Text/Abbrev Text/Balanced
Text/ParseWords Text/Tabs Tie/File Tie/Hash/NamedCapture Tie/Memoize Tie/RefHash Time/Local XSLoader autouse base bignum constant
experimental if lib parent version'
static='Win32 Win32CORE'
for dir in "${EXTENSIONS[@]}"; do
  static+=" $("$HOST/perl" -I"$HOST/lib" -ne 'if (/^NAME = (.*)/) { $_ = $1; s|::|/|g; print }' "$HOST/$dir/Makefile")"
done

miniperl() { "$HOST/miniperl" "$@"; }
xsubpp() { "$HOST/perl" -I"$HOST/lib" "$HOST/lib/ExtUtils/xsubpp" -typemap "$HOST/lib/ExtUtils/typemap" "$@"; }

# The configuration for Windows, and the code that knows the extensions.
(
  cp "$HOST"/{git_version.h,uudmap.h,bitcount.h,mg_data.h} .
  cp "$HOST/lib/Config_git.pl" lib/
  cd win32
  miniperl -I"$HOST/lib" -I. config_sh.PL 'INST_TOP=C:\perl' WIN64=define archname=MSWin32-x64-multi-thread cc=$CC ld=$CC \
    "ccflags=$FLAGS" optimize=-Os "libs=$LIBS" ARCHPREFIX=x86_64-w64-mingw32- make=make useshrplib=false \
    use64bitint=define usethreads=define useithreads=define usemultiplicity=define useperlio=define default_inc_excludes_dot=define \
    d_mymalloc=undef uselongdouble=undef usequadmath=undef usecplusplus=undef SKIP_CCHOME_CHECK=1 \
    cf_by=Coy cf_email=build@invalid "nonxs_ext=${PLAIN//$'\n'/ }" "static_ext=$static" config.gc >../config.sh
  cd ..
  miniperl -I"$HOST/lib" -I. configpm
  cd win32
  miniperl -I../lib -I"$HOST/lib" config_h.PL CONFIG_H=../config.h
  miniperl -I../lib -I"$HOST/lib" create_perllibst_h.pl
) >"$WORK/log" 2>&1

# What the host's build made for Linux is made again for Windows: a few modules, the errors, and the constants of POSIX.
as_windows='BEGIN { $^O = "MSWin32"; require ExtUtils::MakeMaker; *ExtUtils::MakeMaker::WriteMakefile = sub {} }
  $0 = shift; do "./$0"; die $@ if $@'
(
  for file in ext/DynaLoader/DynaLoader dist/XSLoader/XSLoader dist/lib/lib ext/Errno/Errno; do
    name=${file##*/}
    (cd "${file%/*}" && miniperl -I../../lib -I"$HOST/lib" -e "$as_windows" "${name}_pm.PL" && cp "$name.pm" ../../lib/)
  done
  for file in ext/DynaLoader/dl_win32 cpan/Win32/Win32; do
    (cd "${file%/*}" && xsubpp "${file##*/}.xs" >"${file##*/}.c")
  done
  (cd ext/POSIX && miniperl -I../../lib -I"$HOST/lib" -e "$as_windows" Makefile.PL && xsubpp -noprototypes POSIX.xs >POSIX.c)
) >"$WORK/log" 2>&1

compile() {
  local file=$1 define=$2 version=$3 compiler=$CC standard=-std=c99 object=${1#../host/}
  # The folders and the environment that belong to one interpreter are written in C++.
  if [[ $file == win32/perllib.c ]]; then compiler=x86_64-w64-mingw32-g++-posix standard=-std=gnu++17; fi
  # shellcheck disable=SC2086
  "$compiler" "$standard" -Os -Iwin32/include -Iwin32 -I. -I../host/cpan/Encode/Encode -I"$(dirname "$file")" \
    -ffile-prefix-map="$WORK"=. $FLAGS -DPERLDLL $define ${version:+-DXS_VERSION=\"$version\" -DVERSION=\"$version\"} \
    -c "$file" -o "obj/${object//\//_}.o"
}
export -f compile

sources() {
  local file dir version define
  for file in $("$HOST/perl" -ne 'if (/^MICROCORE_SRC/ .. /^$/) { print "$1 " if /([a-z0-9_]+\.c)/ }' win32/GNUmakefile) \
    perlio.c win32/{fcrypt,perllib,runperl,win32,win32sck,win32thread}.c; do
    printf '%s\0' "$file" -DPERL_CORE ''
  done
  printf '%s\0' ext/Win32CORE/Win32CORE.c -DPERL_EXT '' ext/DynaLoader/dl_win32.c -DPERL_CORE ''
  printf '%s\0' cpan/Win32/Win32.c -DPERL_EXT "$(sed -n 's/^our \$VERSION = .\([0-9._]*\).;.*/\1/p' cpan/Win32/Win32.pm)"
  for dir in "${EXTENSIONS[@]}"; do
    version=$(sed -n 's/^XS_VERSION = \([^ ]*\).*/\1/p' "$HOST/$dir/Makefile")
    define='-DPERL_EXT -DDOUBLE_SLASHES_SPECIAL=0'
    case $dir in
      ext/POSIX | ext/attributes) define='' ;;
      ext/re) define+=' -DPERL_EXT_RE_BUILD -DPERL_EXT_RE_DEBUG' ;;
      dist/Time-HiRes) define+=' -DSELECT_IS_BROKEN -DTIME_HIRES_CLOCK_GETTIME -DTIME_HIRES_CLOCK_GETRES' ;;
      cpan/Compress-Raw-Bzip2) define+=' -DBZ_NO_STDIO' ;;
      cpan/Compress-Raw-Zlib)
        define+=' -I../host/cpan/Compress-Raw-Zlib/zlib-src -DNO_VIZ -DZ_SOLO -DZ_PREFIX -DGZIP_OS_CODE=0 -DPerl_crz_BUILD_ZLIB=1 -Dregister='
        ;;
    esac
    # Only what the host's build compiled too: next to it lie files that others include.
    for file in "../host/$dir"/*.c; do
      [[ $file != */dquote.c && -f ${file%.c}.o ]] || continue
      if [[ $dir == ext/POSIX ]]; then file=ext/POSIX/POSIX.c; fi
      printf '%s\0' "$file" "$define" "$version"
    done
  done
}
mkdir obj
sources | xargs -0 -n3 -P"$JOBS" bash -ec 'compile "$@"' _ >"$WORK/log" 2>&1

# The engine of `use re 'debug'` is a second copy of the one in the core. Elsewhere it is a library of its own, here its names would collide.
for name in reg_add_data release_RExC_state populate_anyof_bitmap_from_invlist add_above_Latin1_folds set_ANYOF_arg get_ANYOFM_contents \
  get_ANYOFHbbm_contents populate_bitmap_from_invlist populate_invlist_from_bitmap; do
  echo "Perl_$name Coy_debug_$name"
done >names
for object in obj/ext_re_*.o; do x86_64-w64-mingw32-objcopy --redefine-syms=names "$object"; done
(cd win32 && x86_64-w64-mingw32-windres perlexe.rc ../obj/manifest.o)
# shellcheck disable=SC2086
x86_64-w64-mingw32-g++-posix -static -s -Wl,--no-insert-timestamp,--stack,16777216 -o perl.exe obj/*.o $LIBS

# A library of MinGW that slipped in would be missing on the person's computer.
x86_64-w64-mingw32-objdump -p perl.exe | sed -n 's/.*DLL Name: //p' >imports
if grep -Eiv '^(advapi32|comctl32|kernel32|msvcrt|netapi32|ole32|shell32|user32|userenv|version|winhttp|ws2_32)\.dll$' imports; then
  echo 'perl.exe needs a library that Windows does not have' >&2
  exit 1
fi

python3 -I "$HERE/package.py" "$WORK" "$HERE" "$OUT" "${EXTENSIONS[@]}"
