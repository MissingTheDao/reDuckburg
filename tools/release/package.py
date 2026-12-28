#!/usr/bin/env python3
"""package.py <version> <out folder> linux --zig <folder> --sdl <libSDL3.so.0> --runtime <file>
package.py <version> <out folder> windows

The release file of one system: the program and its licences. Nothing of the game is in it. It is built from the public tree, so what is
published is what is in the package. Linux: linked by the pinned Zig for an old C library, with our own SDL (build_sdl.sh), as one AppImage on the pinned type 2 runtime
(https://github.com/AppImage/type2-runtime, release 20251108). Windows: one zip, built with mingw-w64, SDL inside of the program.
Downloads nothing, and stops at the first check that fails."""
import argparse, hashlib, os, re, shutil, subprocess, sys, tempfile, zipfile

HERE = os.path.dirname(os.path.abspath(__file__))
# The oldest C library that the Linux program runs on; build_sdl.sh and check_elf.sh read it here.
GLIBC = '2.31'
ZIG = '0.17.1'
RUNTIME_SHA256 = '2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d'
NAME = 'reduckburg'
DOCS = ['README.md', 'CHANGELOG.md', 'LICENSE-MIT', 'LICENSE-APACHE', 'NOTICE', 'LICENSES-RUST.txt', 'LICENSES-SDL3-ZIG.txt', 'LICENSES-FONTS.txt']
LINUX_DOCS = ['LICENSES-APPIMAGE.txt']
# Without the version: a new zip unpacked over the old one replaces the program and leaves a folder `game` of the player's alone.
WINDOWS_FOLDER = 'reDuckburg'
WINDOWS = 'x86_64-pc-windows-gnu'


class Fail(Exception):
    pass


def run(*cmd, **more):
    done = subprocess.run(cmd, **more)
    if done.returncode:
        raise Fail('%s ended with %d' % (' '.join(map(str, cmd[:3])), done.returncode))
    return done


def output(*cmd):
    return run(*cmd, capture_output=True, text=True, errors='replace').stdout


def sha256(path):
    with open(path, 'rb') as f:
        return hashlib.file_digest(f, 'sha256').hexdigest()


def check_paths(path):
    """A program must not name folders of the PC that built it."""
    found = re.findall(rb'(?:/(?:home|mnt|media|run/media)/[^/\x00]{1,64}/|/root/|[A-Za-z]:[\\/][Uu][Ss][Ee][Rr][Ss][\\/][^\\/\x00]{1,64}[\\/])', open(path, 'rb').read())
    if found:
        raise Fail('%s names folders of this PC: %s' % (os.path.basename(path), sorted(set(found))[:3]))


def build(tree, version, target, env, *more):
    home = os.path.expanduser('~')
    # The later one wins: the home folder first, the more precise ones after it.
    maps = [(home, 'home'), (os.environ.get('CARGO_HOME', home + '/.cargo'), 'cargo'), (os.environ.get('RUSTUP_HOME', home + '/.rustup'), 'rustup'), (os.path.dirname(tree), 'build'), (tree, NAME)]
    flags = ' '.join('--remap-path-prefix=%s=%s' % m for m in maps) + env.pop('MORE_FLAGS', '')
    folder = os.path.join(os.path.dirname(tree), 'target')
    # SDL is built from C where it is linked in; its files name themselves, too.
    of_c = ' '.join('-ffile-prefix-map=%s=%s' % m for m in maps)
    env.setdefault('CFLAGS_' + target.replace('-', '_'), of_c)
    # The flags of a target are not those of the build scripts, which run here.
    env = dict(os.environ, REDUCKBURG_VERSION=version, CARGO_TARGET_DIR=folder, RUSTFLAGS=flags, **env)
    run('cargo', 'build', '--release', '--locked', '--offline', '--target', target, '-p', NAME, *more, cwd=tree, env=env)
    return os.path.join(folder, target, 'release', NAME)


def linux_program(tree, version, zig, sdl, work):
    zig = os.path.join(zig, 'zig')
    if output(zig, 'version').strip() != ZIG:
        raise Fail('%s is not Zig %s' % (zig, ZIG))
    lib = os.path.join(work, 'sdl')
    os.makedirs(lib)
    shutil.copy2(sdl, os.path.join(lib, 'libSDL3.so.0'))
    os.symlink('libSDL3.so.0', os.path.join(lib, 'libSDL3.so'))
    linker = os.path.join(work, 'cc')
    with open(linker, 'w', newline='\n') as f:
        f.write('#!/bin/sh\nexec "%s" cc -target x86_64-linux-gnu.%s "$@"\n' % (zig, GLIBC))
    os.chmod(linker, 0o755)
    exe = build(tree, version, 'x86_64-unknown-linux-gnu', {
        'CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER': linker, 'SDL3_NO_PKG_CONFIG': '1',
        'ZIG_GLOBAL_CACHE_DIR': os.path.join(work, 'zig-cache'), 'ZIG_LOCAL_CACHE_DIR': os.path.join(work, 'zig-cache'),
        'MORE_FLAGS': ' -Lnative=%s -Clink-arg=-Wl,-rpath,$ORIGIN/lib' % lib})
    run(os.path.join(HERE, 'check_elf.sh'), exe, sdl)
    if '$ORIGIN/lib' not in output('objdump', '-p', exe):
        raise Fail('the program does not look for its libraries in lib/')
    return exe


def windows_program(tree, version):
    if not shutil.which('x86_64-w64-mingw32-windres'):
        raise Fail('x86_64-w64-mingw32-windres is missing')
    exe = build(tree, version, WINDOWS, {'WINDRES': 'x86_64-w64-mingw32-windres', 'PKG_CONFIG_LIBDIR': '/nonexistent'}, '--features', 'static') + '.exe'
    about = output('x86_64-w64-mingw32-objdump', '-p', exe)
    needed = {d.lower() for d in re.findall(r'^\s*DLL Name: (\S+)', about, re.M)}
    foreign = [d for d in needed if re.match(r'vcruntime|msvcp|sdl3|libgcc|libwinpthread|libstdc', d)]
    if not needed or foreign:
        raise Fail('the Windows program needs %s' % (foreign or 'nothing: its list could not be read'))
    if not re.search(r'^Subsystem.*\(Windows GUI\)', about, re.M):
        raise Fail('the Windows program would open a console window')
    data, key = open(exe, 'rb').read(), 'ProductVersion'.encode('utf-16-le')
    if key not in data or not data.split(key, 1)[1][:80].lstrip(b'\0').startswith((version + '\0').encode('utf-16-le')):
        raise Fail('the Windows program does not name version %s' % version)
    if b'level="asInvoker"' not in data:
        raise Fail('the Windows program has no manifest')
    return exe


def appimage(folder, runtime, out):
    with open(os.path.join(folder, 'AppRun'), 'w', newline='\n') as f:
        f.write('#!/bin/sh\nHERE="$(dirname "$(readlink -f "$0")")"\nexec "$HERE/%s" "$@"\n' % NAME)
    os.chmod(os.path.join(folder, 'AppRun'), 0o755)
    with open(os.path.join(folder, NAME + '.desktop'), 'w', newline='\n') as f:
        f.write('[Desktop Entry]\nType=Application\nName=reDuckburg\nComment=Donald Duck: Quack Attack (Goin\' Quackers in America), from your own disc\nExec=%s\nIcon=%s\nCategories=Game;\nTerminal=false\nActions=setup;\n\n[Desktop Action setup]\nName=Setup\nExec=%s --setup\n' % (NAME, NAME, NAME))
    files = folder + '.sqfs'
    run('mksquashfs', folder, files, '-root-owned', '-noappend', '-comp', 'zstd', '-Xcompression-level', '19', '-b', '1M', '-no-xattrs', '-quiet', '-no-progress')
    with open(out, 'wb') as f:
        for part in (runtime, files):
            with open(part, 'rb') as g:
                shutil.copyfileobj(g, f)
    os.chmod(out, 0o755)


def winzip(folder, out):
    with zipfile.ZipFile(out, 'w', zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for base, dirs, files in os.walk(folder):
            dirs.sort()
            for name in sorted(files):
                path = os.path.join(base, name)
                z.write(path, os.path.basename(folder) + '/' + os.path.relpath(path, folder).replace(os.sep, '/'))


def assemble(folder, tree, exe, sdl):
    os.makedirs(folder)
    shutil.copy2(exe, folder)
    for name in DOCS + (LINUX_DOCS if sdl else []):
        place = os.path.join(tree, name)
        if not os.path.isfile(place):
            raise Fail('%s is missing in the public tree' % name)
        shutil.copy2(place, folder)
    if sdl:
        os.makedirs(os.path.join(folder, 'lib'))
        shutil.copy2(sdl, os.path.join(folder, 'lib', 'libSDL3.so.0'))
        for name in (NAME + '.png', '.DirIcon'):
            shutil.copy2(os.path.join(tree, 'crates', NAME, 'assets', NAME + '.png'), os.path.join(folder, name))
    else:
        # The same program once more: by this name it opens its setup (order.rs).
        shutil.copy2(exe, os.path.join(folder, 'Setup.exe'))


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument('version')
    ap.add_argument('out')
    ap.add_argument('system', choices=['linux', 'windows'])
    for name in ('--zig', '--sdl', '--runtime'):
        ap.add_argument(name)
    a = ap.parse_args()
    is_linux = a.system == 'linux'
    if is_linux and not (a.zig and a.sdl and a.runtime):
        ap.error('linux needs --zig, --sdl and --runtime')
    if not re.fullmatch(r'\d+\.\d+\.\d+(-[0-9A-Za-z.]+)?', a.version):
        ap.error('the version is not like 0.1.0 or 0.1.0-test')
    os.makedirs(a.out, exist_ok=True)
    out = os.path.join(os.path.realpath(a.out), '%s-%s-%s' % (NAME, a.version, 'x86_64.AppImage' if is_linux else 'windows-x64.zip'))
    if os.path.exists(out):
        ap.error('%s is already there' % out)
    try:
        if is_linux and sha256(a.runtime) != RUNTIME_SHA256:
            raise Fail('%s is not the pinned AppImage runtime' % a.runtime)
        with tempfile.TemporaryDirectory(prefix='package-', dir=a.out) as work:
            work = os.path.realpath(work)
            tree = os.path.join(work, 'tree')
            export = os.path.join(HERE, 'export_public.py')
            if os.path.isfile(export):
                run(sys.executable, export, tree)
            else:
                # The public repository is that tree already.
                shutil.copytree(os.path.join(HERE, '..', '..'), tree, ignore=shutil.ignore_patterns('.git', 'target'))
            own = re.search(r'^version = "([^"]+)"', open(os.path.join(tree, 'crates', NAME, 'Cargo.toml'), encoding='utf-8').read(), re.M)
            if not own or own.group(1) != a.version.split('-')[0]:
                raise Fail('the program calls itself %s, not %s' % (own and own.group(1), a.version))
            if is_linux:
                exe = linux_program(tree, a.version, os.path.realpath(a.zig), os.path.realpath(a.sdl), work)
            else:
                exe = windows_program(tree, a.version)
            for path in [exe] + ([a.sdl] if is_linux else []):
                check_paths(path)
            folder = os.path.join(work, '%s-%s' % (NAME, a.version) if is_linux else WINDOWS_FOLDER)
            assemble(folder, tree, exe, a.sdl if is_linux else None)
            appimage(folder, os.path.realpath(a.runtime), out) if is_linux else winzip(folder, out)
    except Fail as why:
        print('package: FAILED: %s' % why, file=sys.stderr)
        return 1
    print('package: %s, %d bytes, sha256 %s' % (out, os.path.getsize(out), sha256(out)))
    return 0


if __name__ == '__main__':
    sys.exit(main())
