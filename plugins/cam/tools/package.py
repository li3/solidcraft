"""Build and validate the CAM packages from the registered post descriptors.

Run from the CAM folder with Rust, wasm-tools and solidcraft-cli in PATH.
Use --check to validate packaged settings without changing files.
"""
from pathlib import Path
import argparse
import copy
import json
import os
import shutil
import subprocess
import zipfile

root = Path(__file__).resolve().parents[1]


def command(args, capture=False):
    result = subprocess.run(args, cwd=root, check=True, stdout=subprocess.PIPE if capture else None)
    return result.stdout if capture else None


def description(providers):
    if not providers:
        raise ValueError("Register at least one post")
    merged = {"settings": {}, "hooks": {}}
    for post in providers:
        if post['api'] != 1:
            raise ValueError("Expected the post v1 interface")
        for kind in merged:
            for name, spec in post.get(kind, {}).items():
                prev = merged[kind].setdefault(name, spec)
                if prev != spec:
                    raise ValueError(f"Use distinct names for incompatible settings. Conflict in {name}")
    return merged


def portable_manifest(master):
    # Only the sidebar and permission-bound output differ in the portable
    # package. Share the operation schemas and the post's current fields.
    mobile = json.loads((root/'tools'/'portable.json').read_text(encoding='utf8'))
    mobile['version'] = master['version']
    common = {e['name']: e for e in master['runtime']['entries']}
    for i, item in enumerate(mobile['runtime']['entries']):
        if isinstance(item, str):
            entry = copy.deepcopy(common[item])
            for annotation in ('x-solidcraft-form', 'x-solidcraft-warmup', 'x-solidcraft-browser'):
                entry['input_schema'].pop(annotation, None)
            mobile['runtime']['entries'][i] = entry
    return mobile


def sync_icons(directory, entries, check):
    references = {e['input_schema'].get('x-solidcraft-icon') for e in entries} - {None}
    if not check:
        (directory/'icons').mkdir(parents=True, exist_ok=True)
    for ref in sorted(references):
        path = Path(ref)
        if path.parent != Path('icons') or path.suffix != '.svg':
            raise ValueError(f'Bad icon reference {ref}')
        if check:
            if (directory/path).read_bytes() != (root/path).read_bytes():
                raise RuntimeError(f'Outdated icon {ref}')
        else:
            shutil.copyfile(root/path, directory/path)
    return references


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--cli', default='solidcraft-cli')
    parser.add_argument('--wasm-tools', default='wasm-tools')
    parser.add_argument('--check', action='store_true')
    parser.add_argument('--out', type=Path)
    args = parser.parse_args()
    target = Path(os.environ.get('CARGO_TARGET_DIR',root/'target')).resolve()
    out = args.out.resolve() if args.out else target/'packages'
    if not args.check:
        out.mkdir(parents=True,exist_ok=True)
    providers = json.loads(command(['cargo','run','--locked','--quiet','--bin','machining-cli','--','posts'],True))
    info = description(providers)
    master = json.loads((root/"native/machining/plugin.json").read_text(encoding="utf8"))
    for native, folder, name in [(True,'native/machining','CAM integrated'), (False,'machining','CAM portable')]:
        # The source tree only contains the canonical manifest and artwork.
        # Keep both built packages with Cargo's other build products.
        directory = target/'cam-packages'/folder
        path = directory/'plugin.json'
        m = master if native else portable_manifest(master)
        if args.check and m != json.loads(path.read_text(encoding='utf8')):
            raise RuntimeError(f'Stale manifest {path}')
        icons = sync_icons(directory, m['runtime']['entries'], args.check)
        form = {x['name']:x['input_schema'] for x in m['runtime']['entries']}
        settings = {'post_id':{'title':'Post','type':'string','x-solidcraft-choices':'hook'}, **info['settings']}
        for key,props in [('machine',settings),('hook',info['hooks'])]:
            # Retain the editor's field order. The post catalog travels through a
            # Rust JSON map whose key order need not match the original form.
            previous = form[key]['properties']
            props = {name: props[name] for name in dict.fromkeys([*previous, *props]) if name in props}
            if args.check:
                if form[key]['properties'] != props:
                    raise RuntimeError(f"Stale post settings in {path}")
            else:
                form[key]['properties'] = props
        if not args.check:
            path.write_text(json.dumps(m,indent=2,ensure_ascii=False)+'\n',encoding='utf8',newline='\n')
            build = ['cargo','build','--locked','--release','--lib','--target','wasm32-unknown-unknown']
            if native:
                build += ['--features','native-browser']
            command(build)
            command([args.wasm_tools, 'component', 'new', target/'wasm32-unknown-unknown/release/machining.wasm',
                     '-o',directory/'machining.wasm'])
        command([args.cli,'plugin','check',directory])
        if not args.check:
            with zipfile.ZipFile(out/(name+'.zip'),'w',zipfile.ZIP_DEFLATED) as archive:
                for rel in sorted({'plugin.json', 'machining.wasm'} | icons):
                    archive.write(directory/rel, rel)
    if not args.check:
        command(['cargo','build','--locked','--release','--bin','machining-cli'])
        program = 'machining.exe' if os.name=='nt' else 'machining'
        shutil.copyfile(target/'release'/program.replace('machining','machining-cli'),out/program)


if __name__=='__main__':
    main()
