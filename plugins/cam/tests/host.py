"""Run both CAM packages in the real SolidCraft plugin test harness.

Usage: python tests/host.py path/to/solidcraft-cli.exe [path/to/logs]
Each test runs in SolidCraft's scratch directory. No live design is modified.
"""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import zipfile

src = Path(__file__).resolve().parents[1]
build = Path(os.environ.get('CARGO_TARGET_DIR', src/'target')).resolve()/'cam-packages'
cli = Path(sys.argv[1]).resolve()
logs = Path(sys.argv[2]).resolve() if len(sys.argv) > 2 else None
cases = {}


def case(name, entry, params, expect=None, design='sample.sc'):
    item = dict(entry=entry, params=params, expect=expect or {})
    if design:
        item['design'] = design
    cases[name] = item


def reply(**fields):
    return dict(reply=dict(result=dict(ok=True, **fields)))


def error(message):
    return dict(error='invalid_input', message=message)


case('paths', 'paths', {}, reply(workspace_view=dict(type='motion', carving=False)))
case('simulate', 'simulate', {}, reply(workspace_view=dict(type='motion', carving=True)))
case('library', 'library', {}, reply(workspace_view=dict(type='library')))
case('settings', 'machine', dict(post_id='altmill', clearance=18, dwell_s=3, accessory=True), reply())
case('missing-post', 'machine', dict(post_id='missing'), error('unavailable'))
case('bad-hook', 'hook', dict(stage='before_m',code=3,block='G0 X4'), error('Use comments'))
case('check', 'check', {}, reply(operations=5, setups=3, tools=4))
case('plan','plan',{},reply(workspace_view=dict(type='motion')))
case('post','post',dict(record='1'),reply(nc=dict(name='01-S1-OP1-face-T1')))
case('invalid-post','post',dict(record='9999'),dict(error='invalid_input'))
for n in [4,5]:
    case('cutter'+str(n),'post',dict(record=str(n)),error('Verify T'))
case('blank', 'setup', dict(record='new', name='Top', x=120, y=80, z=14,
     part_x=100, part_y=60, part_z=10, x_ref="center", y_ref="center"), reply(setups=1, tools=0), None)
case('copy', 'setup', dict(record='2', action='copy'), reply(setups=4))
case('confirm', 'setup', dict(record='1', action='delete'), error('Confirm the deletion'))
case('stock', 'stock', dict(record='1', origin="upper_right",x=420,x_ref="center",zero_z="bottom",z_ref="max",dz=3.0), reply())
case('new', 'tool', dict(record='1', action='copy', id=23, name='New tool'), reply(tools=5))
case('edit-tool', 'tool', dict(record='1', feed=1000, entry=300), reply(tools=4))
case('used', 'tool', dict(record='1', action='delete', remove=True), error('This tool is in use'))
case('create', 'create', dict(setup='2', kind='profile'), dict(error='interactive_required', message='requires the app form'))
case('face', 'face', dict(record='new', setup='1', tool='T2', name="Skim",end_ref="start",end_offset=-0.5), reply())
case('profile', 'profile', dict(record='3', setup='2', tool='T2', tabs=6), reply())
case('pocket', 'pocket', dict(record='new', setup='3', tool='T1', name='Dish',
     px=18, py=24, width=70,height=35,end_ref="start",end_offset=-3,ramp=22,entry_type="ramp"), reply())
case('edge-finish', 'edge-finish', dict(record='4', setup='3', tool='T3', end_ref="form",end_offset=0.2,lead_in=True,in_radius=11), reply())
case('inset', 'profile', dict(record='5', setup='3', tool='T4', mode='inset',inset=19), reply())
case('no-pick','profile',dict(record='5',setup='3',tool='T4',mode='on_line',source='pick'),error('Pick a sketch curve'))
case('clearing','clearing',dict(record='new',setup='1',tool='T1',step=1,optimal_load=1.5),reply())
case('direction','face',dict(record='1',setup='1',tool='T1',direction='climb',entry_type='helix',helix_diameter=3,pitch=0.4),reply())
case('wrong-tool', 'profile', dict(record='3', setup='2', tool='T3',mode='outside'), error("outside the dialog hook's available choices"))
case('machine', 'machine', dict(clearance=16, dwell_s=4, controlled=True, accessory=True), reply())
case('hook', 'hook', dict(stage='before_program',block='(Check zero)\nG17 G21', remove=False), reply())
case('load', 'load', dict(json=(src/'examples'/'plate.json').read_text(encoding='utf8')),
     reply(setups=3, tools=4), None)
case('overwrite', 'load', dict(json='{}'), error('Only attach a project'))
case('enter', 'enter', dict(workspace='cam'))
case('changed', 'changed', dict(design={}))
for key in ['edit', 'newsetup', 'newcut', 'newtool', 'refresh']:
    case(key, key, dict(panel='plan', path='/tree', row='t3', event='edit', value=None))


def fixture(path):
    """Build a test part in an isolated plugin root and grant no output access."""
    root=path.parent
    def run(command,params,design=None,save=None):
        args=[cli,'--plugins-dir',root/'plugins','--keep-plugin-approvals','exec']
        if design:args+=['--in',design]
        if save:args+=['--save',save]
        return json.loads(subprocess.check_output([*args,command,json.dumps(params)]))
    package=root/'cam.zip'
    base=build/'native'/'machining'
    with zipfile.ZipFile(package,'w',zipfile.ZIP_DEFLATED) as archive:
        for p in base.rglob('*'):
            if p.is_file():archive.write(p,p.relative_to(base).as_posix())
    grant=run('plugin.install',dict(path=str(package),dry_run=True))
    assert grant['permissions']['files']==[] and not grant['permissions']['net']
    run('plugin.install',dict(path=str(package),approval=grant['approval'],archive=grant['archive'],approve=dict(folders=[])))
    run('solid.box',dict(length=360,width=240,height=24),save=root/'blank.sc')
    run('solid.box',dict(length=60,width=35,height=8,corner=[20,20,20],operation='cut'),root/'blank.sc',root/'part.sc')
    info=run('model.faces',dict(body='Body1'),root/'part.sc')
    floor=next(f for f in info['faces'] if f['name']=='F2:-z')
    init=dict(path=grant['folder'],approval=grant['approval'])
    run('plugin.run',dict(**init,entry='load',params=cases['load']['params']),root/'part.sc',path)
    q=dict(record='new',setup='3',tool='T1',boundary='surface',end_ref='surface',
           end_offset=0,pattern='adaptive',entry_type='helix',helix_diameter=3,pitch=0.5,
           optimal_load=1.2,step=2,direction='climb')
    picked=dict(type='face',body='Body1',point=floor['point'],index=floor['index'])
    case('pick-floor','pocket',dict(**q,surface='pick',floor_pick=[picked]),reply())
    case('invalid-floor','pocket',dict(**q,surface='F0'),error("Select a single horizontal"))
    q['surface']='F'+str(floor['index'])
    case('floor','pocket',q,reply())
    result=root/'floor.sc'
    run('plugin.run',dict(**init,entry='pocket',params=q),path,result)
    read=run('plugin.run',dict(**init,entry='simulate',params={}),result)['result']['workspace_view']
    assert not read['skipped'] and len(read['ops'])==6
    assert min(m[2] for m in read['ops'][-1]['moves'])==-4

def test(directory):
    with tempfile.TemporaryDirectory(prefix='cam-test-') as scratch:
        package = Path(scratch)/'machining'
        shutil.copytree(build/directory, package)
        manifest = json.loads((package/'plugin.json').read_text(encoding='utf8'))
        active = {e['name'] for e in manifest['runtime']['entries']}
        tmp = package/'tests'
        tmp.mkdir()
        fixture(tmp/'sample.sc')
        for name, item in cases.items():
            if item['entry'] in active:
                if directory=='machining' and item['entry']=='post':
                    item=dict(item,params=dict(item['params'],run='Trial'))
                    if name=='post':item['expect']=dict(files=['output/Trial/01-S1-OP1-face-T1.nc'])
                (tmp/(name+'.json')).write_text(json.dumps(item), encoding='utf8')
        cmd = [str(cli), 'plugin', 'test', str(package), '--require-cases']
        if logs:
            cmd += ['--out', str(logs/directory)]
        print('Testing', directory, flush=True)
        return subprocess.call(cmd)


if __name__ == '__main__':
    sys.exit(max(test('machining'), test('native/machining')))
