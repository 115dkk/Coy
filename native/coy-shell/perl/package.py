"""Puts the built perl.exe, its modules and every notice that belongs to them into the folder of Coy's shell.

    package.py <build folder> <this folder> <folder of the shell> <extension>...

The modules go without their documentation, which would be two thirds of them. What it says about copyright and licences is kept in
licenses/perl/modules.txt.
"""

import re
import shutil
import sys
from pathlib import Path

CHANGED = '2026-12-31'

# Modules at the top, whole folders of modules, and single files out of other folders.
TOP = set('''AutoLoader Carp Config Cwd Digest DirHandle DynaLoader Encode English Env Errno Exporter Fcntl FileCache FileHandle FindBin IO
Memoize POSIX PerlIO SelectSaver SelfLoader Socket Storable Symbol UNIVERSAL XSLoader _charnames attributes autouse base bigfloat bigint
bignum bigrat builtin bytes charnames constant deprecate encoding experimental feature fields filetest if integer less lib locale
meta_notation mro open overload overloading parent re sigtrap sort stable strict subs utf8 vars version warnings'''.split())
FOLDERS = set('''Carp Compress Data Digest Encode Exporter File Getopt Hash IO JSON List MIME Math Scalar Sub Text Tie Time overload version
warnings'''.split())
SINGLE = set('''Class/Struct.pm Config_git.pl Config_heavy.pl IPC/Open2.pm IPC/Open3.pm PerlIO/encoding.pm PerlIO/scalar.pm PerlIO/via.pm
PerlIO/via/QuotedPrint.pm Sys/Hostname.pm Term/ANSIColor.pm Unicode/Normalize.pm Unicode/UCD.pm'''.split())
# What was made again for Windows.
FOR_WINDOWS = 'Config.pm Config_git.pl Config_heavy.pl DynaLoader.pm Errno.pm XSLoader.pm lib.pm'.split()

LICENCE = re.compile(rb'copyright|licen[cs]e|redistribution|permission (?:is hereby granted|to use)', re.I)
NOTICE = re.compile(
    rb'copyright\s*(?:\(c\)|\d|[a-z]+,)|\(c\) \d{4}|permission (?:is hereby granted|to use)|redistribution and use'
    rb'|this notice (?:must|may)|public domain',
    re.I,
)
DOCUMENTATION = re.compile(rb'(?ms)^=[a-zA-Z].*?(?:^=cut\b[^\n]*(?:\n|\Z)|\Z)')


def wanted(path):
    name = path.as_posix()
    if path.parts[0] == 'unicore':
        tables = path.suffix in {'.pl', '.pm'} and not path.name.startswith('Test')
        return tables or path.name in {'version', 'Blocks.txt', 'SpecialCasing.txt'}
    if name in SINGLE:
        return True
    # It downloads with programs that Coy's shell does not have.
    if path.suffix != '.pm' or name == 'File/Fetch.pm':
        return False
    return path.parts[0] in FOLDERS or len(path.parts) == 1 and path.stem in TOP


def modules(build):
    host, source = build / 'host/lib', build / 'src'
    found = {file.relative_to(host).as_posix(): file for file in host.rglob('*') if file.is_file() and wanted(file.relative_to(host))}
    found.update({name: source / 'lib' / name for name in FOR_WINDOWS})
    found['Win32.pm'] = source / 'cpan/Win32/Win32.pm'
    found['Win32CORE.pm'] = source / 'ext/Win32CORE/Win32CORE.pm'
    return sorted(found.items())


def without_documentation(name, text, credits):
    def cut(block):
        for part in re.split(rb'(?m)(?=^=head[12] )', block[0]):
            if LICENCE.search(part):
                credits.append(name.encode() + b'\n' + part.strip() + b'\n')
        # An error names a line, so the lines stay where they are.
        return b'\n' * block[0].count(b'\n')

    code = DOCUMENTATION.sub(cut, text)
    if code == text:
        return text
    note = f'# Coy {CHANGED}: without its documentation. Its notices are in licenses/perl/modules.txt.\n'.encode()
    return note + code.rstrip(b'\n') + b'\n'


def notices_of_the_code(source, extensions):
    patterns = ['*.[ch]', 'win32/*.[ch]', 'win32/include/**/*.h', 'ext/Win32CORE/*.c', 'cpan/Win32/*.xs', 'ext/DynaLoader/dl_win32.xs']
    patterns += ['ext/DynaLoader/dlutils.c'] + [f'{folder}/**/*' for folder in extensions]
    kept = [b'The MD5 implementation is derived from the RSA Data Security, Inc. MD5 Message-Digest Algorithm.']
    seen = set()
    for pattern in patterns:
        for file in sorted(source.glob(pattern)):
            if not file.is_file() or file.suffix not in {'.c', '.h', '.inc', '.ucm', '.xs'} or file.name == 'config.h':
                continue
            if 't' in file.relative_to(source).parts:
                continue
            text = file.read_bytes()
            head = file.suffix == '.ucm'
            for block in [text.split(b'<code_set_name>', 1)[0][:5000]] if head else re.findall(rb'/\*.*?\*/', text, re.S):
                if NOTICE.search(block) and block not in seen:
                    seen.add(block)
                    kept += [file.relative_to(source).as_posix().encode(), block]
    return b'\n\n'.join(kept) + b'\n'


def main():
    build, here, out = (Path(argument) for argument in sys.argv[1:4])
    source, library, notices = build / 'src', out / 'usr/lib', out / 'licenses/perl'
    for folder in (library, notices, out / 'usr/bin'):
        folder.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source / 'perl.exe', out / 'usr/bin/perl.exe')

    credits = []
    for name, file in modules(build):
        text = file.read_bytes()
        target = library / name
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(without_documentation(name, text, credits) if name.endswith('.pm') else text)

    (notices / 'modules.txt').write_bytes(b'\n'.join(credits))
    (notices / 'code.txt').write_bytes(notices_of_the_code(source, sys.argv[4:]))
    for name, file in {
        'AUTHORS.txt': source / 'AUTHORS',
        'Artistic.txt': source / 'Artistic',
        'README.txt': source / 'README',
        'bzip2.txt': source / 'cpan/Compress-Raw-Bzip2/bzip2-src/LICENSE',
        'unicode-data.txt': source / 'lib/unicore/ReadMe.txt',
        'unicode.txt': here / 'unicode-license.txt',
    }.items():
        shutil.copyfile(file, notices / name)
    (notices / 'COY.txt').write_text(f'''Perl 5.42.2 as Coy changed it on {CHANGED}, under the Artistic License (Artistic.txt).
Perl is Copyright (C) 1993 - 2026 by Larry Wall and others.

This is not the Standard Version, which is at https://www.cpan.org/src/5.0/perl-5.42.2.tar.xz.
It is one program with the most used modules, without the documentation. It writes LF, takes its text as
UTF-8, finds the folders of Coy's shell, and runs a command that is one string in Coy's bash.

The source with all changes is the file coy-perl-source of every release of Coy:
https://github.com/115dkk/Coy/releases
''')


main()
