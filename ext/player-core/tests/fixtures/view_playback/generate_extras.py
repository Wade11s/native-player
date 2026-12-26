import ast, json, math, pathlib, re, inspect, importlib, importlib.machinery, importlib.util, sys, types
from enum import Enum

UP = pathlib.Path('/Users/hwj/Desktop/SI/NativePlayer/.cache/gridplayer-upstream')
for pkg, rel in [('gridplayer', 'gridplayer'), ('gridplayer.params', 'gridplayer/params')]:
    m = types.ModuleType(pkg); m.__path__ = [str(UP / rel)]
    m.__spec__ = importlib.machinery.ModuleSpec(pkg, loader=None, is_package=True)
    sys.modules[pkg] = m
spec_env = importlib.util.spec_from_file_location('gridplayer.params.env', UP / 'gridplayer/params/env.py')
env_mod = importlib.util.module_from_spec(spec_env)
sys.modules['gridplayer.params.env'] = env_mod
spec_env.loader.exec_module(env_mod)
sys.modules['gridplayer.params'].env = env_mod
static = importlib.import_module('gridplayer.params.static')
VideoTransform = static.VideoTransform

def ser(v):
    if isinstance(v, Enum): return v.value
    if isinstance(v, (set, frozenset)): return sorted(ser(x) for x in v)
    if isinstance(v, (list, tuple)): return [ser(x) for x in v]
    if isinstance(v, dict): return {str(k.value if isinstance(k, Enum) else k): ser(val) for k, val in v.items()}
    if isinstance(v, (str, int, float, bool)) or v is None: return v
    return str(v)

out_p = UP.parent / 'np-view-playback-oracle/oracle.json'
data = json.loads(out_p.read_text())

# --- time_txt.py parse_time_txt / timestamp_txt ---
tt_src = (UP / 'gridplayer/utils/time_txt.py').read_text()
tt_tree = ast.parse(tt_src)
tt_ns = {'re': re, '__builtins__': __builtins__}
for n in tt_tree.body:
    if isinstance(n, ast.Assign):
        try:
            for t in n.targets:
                if isinstance(t, ast.Name): tt_ns[t.id] = ast.literal_eval(n.value)
        except Exception:
            try: tt_ns[t.id] = eval(compile(ast.Expression(n.value), '<t>', 'eval'), tt_ns)
            except Exception: pass
# Also regex compiled constants (re.compile(...))
for n in tt_tree.body:
    if isinstance(n, ast.Assign):
        for t in n.targets:
            if isinstance(t, ast.Name) and t.id not in tt_ns:
                try: tt_ns[t.id] = eval(compile(ast.Expression(n.value), '<t>', 'eval'), dict(tt_ns, re=re))
                except Exception: pass
for n in tt_tree.body:
    if isinstance(n, ast.FunctionDef):
        exec(compile(ast.Module(body=[n], type_ignores=[]), '<tt>', 'exec'), tt_ns)

# --- view transform functions with exact constants ---
v_src = (UP / 'gridplayer/dialogs/video_parameters_view.py').read_text()
v_tree = ast.parse(v_src)
v_ns = {'VideoTransform': VideoTransform, '__builtins__': __builtins__}
for n in v_tree.body:
    if isinstance(n, ast.Assign):
        ids = [t.id for t in n.targets if isinstance(t, ast.Name)]
        if any(k in ids for k in ('FLIP_ACROSS', 'FLIP_UP_DOWN', 'TRANSFORM_PARTS', '_TRANSFORMS')):
            exec(compile(ast.Module(body=[n], type_ignores=[]), '<v>', 'exec'), v_ns)
for n in v_tree.body:
    if isinstance(n, ast.FunctionDef) and n.name in ('transform_of', 'turned', 'flipped_parts', 'flipped'):
        exec(compile(ast.Module(body=[n], type_ignores=[]), '<v>', 'exec'), v_ns)

FL_ACROSS = v_ns['FLIP_ACROSS']; FL_UD = v_ns['FLIP_UP_DOWN']
assert v_ns['transform_of'](0, None) == VideoTransform.NONE
assert v_ns['transform_of'](90, None) == VideoTransform.ROTATE_90
assert v_ns['transform_of'](450, None) == VideoTransform.ROTATE_90
assert v_ns['flipped'](VideoTransform.HFLIP, FL_ACROSS) == VideoTransform.NONE

tf_comp_cases = []
for t in VideoTransform:
    for turn in (0, 90, 180, 270, 360, 450, -90):
        tf_comp_cases.append({
            'function': 'turned', 'transform': t.value, 'turn': turn,
            'result': ser(v_ns['turned'](t, turn)),
        })
    for fl in (FL_ACROSS, FL_UD):
        tf_comp_cases.append({
            'function': 'flipped', 'transform': t.value, 'flip': fl,
            'result': ser(v_ns['flipped'](t, fl)),
        })

tf_of_cases = []
for turn in (0, 90, 180, 270, 360, 450, -90):
    for fl in (None, FL_ACROSS, FL_UD):
        tf_of_cases.append({'turn': turn, 'flip': fl, 'result': ser(v_ns['transform_of'](turn, fl))})

# --- mpv_player/picture.py lavfi_filter / unavailable_fields with filter capability profiles ---
p_src = (UP / 'gridplayer/mpv_player/picture.py').read_text()
p_tree = ast.parse(p_src)
vp_json = data['video_picture_schema']
p_ns = {
    'math': math, '__builtins__': __builtins__,
    'ADJUST_FIELDS': tuple(vp_json['ADJUST_FIELDS']),
    'PICTURE_MIN': -100, 'PICTURE_MAX': 100, 'AMOUNT_MAX': 100,
    'plain_number': lambda v: f"{v:.4f}".rstrip("0").rstrip("."),
}
# Populate all simple constants/shader templates in order
for n in p_tree.body:
    if isinstance(n, ast.Assign):
        for t in n.targets:
            if isinstance(t, ast.Name):
                try: p_ns[t.id] = eval(compile(ast.Expression(n.value), '<p>', 'eval'), p_ns)
                except Exception: pass
# Extract needed function ASTs in dependency order (repeated passes)
fn_nodes = [n for n in p_tree.body if isinstance(n, ast.FunctionDef)]
for _ in range(3):
    for n in fn_nodes:
        try: exec(compile(ast.Module(body=[n], type_ignores=[]), '<p>', 'exec'), p_ns)
        except Exception: pass

# Exact VideoPicture class built from verbatim upstream @property bodies
vp_src = (UP / 'gridplayer/models/video_picture.py').read_text()
vp_tree = ast.parse(vp_src)
defaults = vp_json['defaults']
prop_defs = []
for item in next(n for n in vp_tree.body if isinstance(n, ast.ClassDef) and n.name == 'VideoPicture').body:
    if isinstance(item, ast.FunctionDef) and any(ast.unparse(d) == 'property' for d in item.decorator_list):
        prop_defs.append(ast.unparse(item))
P_ns = {'math': math, 'PICTURE_MIN': -100, 'PICTURE_MAX': 100, 'SHARPEN_MAX': 2.0, 'AMOUNT_MAX': 100,
        'ADJUST_FIELDS': tuple(vp_json['ADJUST_FIELDS']), 'EFFECT_FIELDS': tuple(vp_json['EFFECT_FIELDS']),
        '_DEFAULTS': defaults, '__builtins__': __builtins__}
cls_code = 'class VideoPictureModel:\n    def __init__(self, **kw):\n        for k, v in _DEFAULTS.items():\n            setattr(self, k, kw.get(k, v))\n'
cls_code += '\n'.join('    ' + l for l in '\n\n'.join(prop_defs).splitlines()) + '\n'
exec(compile(cls_code, '<vp2>', 'exec'), P_ns)
P = P_ns['VideoPictureModel']
p_ns['plain_number'] = lambda v: f"{v:.4f}".rstrip("0").rstrip(".")

NEEDED = p_ns.get('_NEEDED_FILTERS', {})
all_needed = set()
for v in NEEDED.values(): all_needed |= set(v)
print('_NEEDED_FILTERS:', NEEDED)

profiles = [
    ('all_filters', set(all_needed)),
    ('mac_no_unsharp', set(all_needed) - {'unsharp'}),
    ('eq_only_no_lutyuv', {'eq'} | (set(all_needed) - {'lutyuv'})),
    ('lutyuv_no_eq', {'lutyuv'} | (set(all_needed) - {'eq'})),
    ('no_filters', set()),
]
pic_inputs = [k['input'] for k in data['picture_property_cases']]
lavfi_cases = []
for label, avail in profiles:
    has_f = lambda names, _a=avail: all(nm in _a for nm in names)
    uf = sorted(p_ns['unavailable_fields'](has_f))
    for kw in pic_inputs:
        pic = P(**kw)
        lf = p_ns['lavfi_filter'](pic, has_f)
        lavfi_cases.append({'profile': label, 'input': kw, 'lavfi_filter': lf, 'unavailable_fields': uf})

# Hard assert lavfi behavior matches upstream docstring ("None with no effect" for shader; empty for nothing)
assert p_ns['shader'](P()) is None
assert isinstance(p_ns['lavfi_filter'](P(), lambda names: True), str)

# --- go_to_of & loop_time_txt ---
pb_src = (UP / 'gridplayer/dialogs/video_parameters_playback.py').read_text()
pb_tree = ast.parse(pb_src)
pb_ns = {
    'parse_time_txt': tt_ns['parse_time_txt'],
    'timestamp_txt': tt_ns['timestamp_txt'],
    'translate': lambda _c, s: s,
    '__builtins__': __builtins__,
}
for n in pb_tree.body:
    if isinstance(n, ast.FunctionDef) and n.name in ('go_to_of', 'loop_time_txt'):
        exec(compile(ast.Module(body=[n], type_ignores=[]), '<pb>', 'exec'), pb_ns)

assert pb_ns['go_to_of']('50%') == ('percent', 0.5)
assert pb_ns['loop_time_txt'](None) == ''

go_cases = []
for s in ['50%', '50,5%', ' 25 %', '0%', '100%', '-1%', '100.1%', '101%', 'abc%', '', '1:05', '0:30.5', '1:02:03', '01:02:03.250', '10', '75.5', '-5', '1:99', '  1:05  ']:
    r = pb_ns['go_to_of'](s)
    go_cases.append({'input': s, 'result': ser(r)})

loop_cases = []
for ms in [None, 0, 50, 500, 1000, 65000, 65500, 65550, 3600000, 3723500, 3599000, 123456]:
    loop_cases.append({'time_ms': ms, 'result': ser(pb_ns['loop_time_txt'](ms))})

# parse_time_txt standalone extra cases
pt_cases = [{'input': s, 'result': ser(tt_ns['parse_time_txt'](s))} for s in ['1:05', '0:30.5', '1:02:03', '90', '1.25', 'abc', '', '1:70', '-3']]

data['transform_composition_cases'] = tf_comp_cases
data['transform_of_cases'] = tf_of_cases
data['picture_lavfi_capability_cases'] = lavfi_cases
data['go_to_cases'] = go_cases
data['loop_time_txt_cases'] = loop_cases
data['parse_time_txt_cases'] = pt_cases
out_p.write_text(json.dumps(data, indent=2, ensure_ascii=False) + '\n')

readme_p = out_p.parent / 'README.md'
rt = readme_p.read_text()
if '## Additional sections (generated by `generate_extras.py`)' not in rt:
    rt += (
        "\n## Additional sections (generated by `generate_extras.py`)\n"
        "- `transform_composition_cases` (`turned(transform, turn)` over all 8 `VideoTransform` × 7 turns incl. wrap 450/-90, and `flipped(transform, flip)` over `'across'`/`'up_down'` flips) and `transform_of_cases` (`transform_of(turn, flip)` exact mapping using `across`/`up_down` flip strings). `FLIP_ACROSS = \"across\"`, `FLIP_UP_DOWN = \"up_down\"`.\n"
        "- `picture_lavfi_capability_cases`: exact `lavfi_filter(picture, has_filters)` strings and `unavailable_fields(has_filters)` sorted lists for 5 simulated FFmpeg filter capability profiles (`all_filters`, `mac_no_unsharp`, `eq_only_no_lutyuv`, `lutyuv_no_eq`, `no_filters`).\n"
        "- `go_to_cases` (`go_to_of(text)` → `[\"percent\", fraction]` or `[\"time\", ms]` or `null`), `loop_time_txt_cases` (`loop_time_txt(time_ms)` loop box label, `None` → `\"\"`, fractional seconds keep trailing-zero-stripped decimals like `1:05.5`), `parse_time_txt_cases` (`parse_time_txt` errors/valid formats).\n"
    )
readme_p.write_text(rt)
(out_p.parent / 'generate_extras.py').write_text(pathlib.Path(__file__).read_text())
print('EXTRA ORACLE SECTIONS WRITTEN:', {
    k: len(data[k]) for k in ['transform_composition_cases', 'transform_of_cases', 'picture_lavfi_capability_cases', 'go_to_cases', 'loop_time_txt_cases', 'parse_time_txt_cases']
})
