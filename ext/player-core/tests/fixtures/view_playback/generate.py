import ast, json, math, pathlib, importlib, importlib.machinery, importlib.util, sys, types
from enum import Enum
from fractions import Fraction
from typing import NamedTuple

UP = pathlib.Path('/Users/hwj/Desktop/SI/NativePlayer/.cache/gridplayer-upstream')

# Load params.env and params.static without Qt
for pkg, rel in [('gridplayer', 'gridplayer'), ('gridplayer.params', 'gridplayer/params'), ('gridplayer.models', 'gridplayer/models'), ('gridplayer.mpv_player', 'gridplayer/mpv_player'), ('gridplayer.utils', 'gridplayer/utils')]:
    m = types.ModuleType(pkg); m.__path__ = [str(UP / rel)]
    m.__spec__ = importlib.machinery.ModuleSpec(pkg, loader=None, is_package=True)
    sys.modules[pkg] = m
spec_env = importlib.util.spec_from_file_location('gridplayer.params.env', UP / 'gridplayer/params/env.py')
env_mod = importlib.util.module_from_spec(spec_env)
sys.modules['gridplayer.params.env'] = env_mod
spec_env.loader.exec_module(env_mod)
sys.modules['gridplayer.params'].env = env_mod
static = importlib.import_module('gridplayer.params.static')
for name in dir(static):
    if not name.startswith('_'): setattr(sys.modules['gridplayer.params'], name, getattr(static, name))

QT_NAMES = {
    'Qt', 'QColor', 'QColorSpace', 'QImage', 'QPainter', 'QPainterPath', 'QPen', 'QPixmap', 'QSize', 'QPoint', 'QPointF',
    'QRect', 'QRectF', 'QEvent', 'pyqtSignal', 'QWidget', 'QFontDatabase', 'QTransform', 'QTimer', 'QElapsedTimer',
    'QPainter', 'Image', 'Surface',
}

def ser(v):
    if isinstance(v, Enum): return v.value
    if isinstance(v, Fraction): return f"{v.numerator}/{v.denominator}" if v.denominator != 1 else v.numerator
    if isinstance(v, (set, frozenset)): return sorted(ser(x) for x in v)
    if isinstance(v, (list, tuple)): return [ser(x) for x in v]
    if isinstance(v, dict):
        out = {}
        for k, val in v.items():
            ks = k.value if isinstance(k, Enum) else (str(k) if not isinstance(k, (str, int, bool)) else k)
            out[ks] = ser(val)
        return out
    if hasattr(v, '_asdict'): return ser(v._asdict())
    if isinstance(v, (str, int, float, bool)) or v is None: return v
    # dataclass-like simple object with __dict__
    if hasattr(v, '__dict__'):
        return {kk: ser(vv) for kk, vv in v.__dict__.items() if not kk.startswith('_')}
    raise TypeError(f'unserializable {type(v)}: {v}')

def is_pure_ast(node, extra_allowed=()):
    for n in ast.walk(node):
        if isinstance(n, ast.Name):
            if n.id in QT_NAMES: return False
            if n.id.startswith('Q') and n.id[1:2].isupper(): return False
        if isinstance(n, ast.Attribute) and isinstance(n.value, ast.Name):
            if n.value.id in QT_NAMES or n.value.id in ('QPixmap', 'QColor'): return False
    return True

# ---------------------------------------------------------------------------
# 1. VideoPicture pure properties + VideoPicture schema spec
# ---------------------------------------------------------------------------
vp_src = (UP / 'gridplayer/models/video_picture.py').read_text()
vp_tree = ast.parse(vp_src)
vp_ns = {'math': math, 'PICTURE_MIN': -100, 'PICTURE_MAX': 100}
for n in vp_tree.body:
    if isinstance(n, ast.Assign):
        # simple constant assigns (ignore Annotated _Value etc.)
        try:
            for t in n.targets:
                if isinstance(t, ast.Name):
                    val = ast.literal_eval(n.value)
                    vp_ns[t.id] = val
        except Exception:
            pass
if 'SHARPEN_MAX' not in vp_ns: vp_ns['SHARPEN_MAX'] = 2.0
if 'AMOUNT_MAX' not in vp_ns: vp_ns['AMOUNT_MAX'] = 100
vp_ns['__builtins__'] = __builtins__

# Build Picture class with properties extracted verbatim from AST
prop_defs = []
field_defaults = {}
field_ranges = {}
cls_node = next(n for n in vp_tree.body if isinstance(n, ast.ClassDef) and n.name == 'VideoPicture')
for item in cls_node.body:
    if isinstance(item, ast.AnnAssign) and isinstance(item.target, ast.Name):
        fname = item.target.id
        # default literal
        try: dflt = ast.literal_eval(item.value) if item.value else None
        except Exception: dflt = None
        field_defaults[fname] = dflt
        # find Field(ge=..., le=...) inside Annotated value node
        src_seg = ast.get_source_segment(vp_src, item.annotation)
        rng = {'type': 'bool' if 'bool' in src_seg else 'int'}
        if 'PICTURE_MIN' in src_seg: rng.update(ge=-100, le=100)
        elif 'LEVELS_MIN' in src_seg: rng.update(ge=2, le=16)
        elif 'AMOUNT_MIN' in src_seg: rng.update(ge=1, le=100)
        field_ranges[fname] = rng
    if isinstance(item, ast.FunctionDef):
        decos = [ast.unparse(d) for d in item.decorator_list]
        if 'property' in decos:
            assert is_pure_ast(item), f'non-pure property {item.name}'
            prop_defs.append((item.name, ast.unparse(item)))

cls_code = 'class VideoPictureModel:\n    def __init__(self, **kw):\n'
cls_code += '        for k, v in _DEFAULTS.items():\n            setattr(self, k, kw.get(k, v))\n'
cls_code += '\n'.join('    ' + l for l in '\n\n'.join(code for _, code in prop_defs).splitlines()) + '\n'
vp_ns['_DEFAULTS'] = field_defaults
exec(compile(cls_code, '<vp>', 'exec'), vp_ns)
VPM = vp_ns['VideoPictureModel']
plain_number = None
pn_node = next(n for n in vp_tree.body if isinstance(n, ast.FunctionDef) and n.name == 'plain_number')
exec(compile(ast.Module(body=[pn_node], type_ignores=[]), '<pn>', 'exec'), vp_ns)
plain_number = vp_ns['plain_number']

# Hard sanity asserts on VideoPicture rules
assert VPM(grayscale=True, saturation=80).saturation_shown == -100
assert VPM(grayscale=True, sepia=True, saturation=80).saturation_shown == 80
assert VPM().is_changed is False and VPM(grayscale=True).is_changed is True
assert VPM(brightness=100).brightness_shift == 1.0
assert VPM(contrast=100).contrast_factor == 2.0
assert abs(VPM(gamma=0).gamma_power - 1.0) < 1e-12
assert VPM(sharpen_amount=50).sharpen_strength == 1.0
assert plain_number(1.234567) == '1.2346' and plain_number(0.5000) == '0.5'

# Validate case inputs against field_ranges (skip out-of-range)
def valid_pic_fields(kw):
    for k, v in kw.items():
        r = field_ranges[k]
        if r['type'] == 'bool' and not isinstance(v, bool): return False
        if r['type'] == 'int':
            if not isinstance(v, int) or isinstance(v, bool): return False
            if 'ge' in r and v < r['ge']: return False
            if 'le' in r and v > r['le']: return False
    return True

# ---------------------------------------------------------------------------
# 2. mpv_player/picture.py pure functions
# ---------------------------------------------------------------------------
mpic_src = (UP / 'gridplayer/mpv_player/picture.py').read_text()
mpic_tree = ast.parse(mpic_src)
# Inspect constants from top of picture.py via safe literal eval
mp_ns = dict(vp_ns)
mp_ns.update({'math': math, 'Iterable': __import__('collections.abc').abc.Iterable if False else object, 'Callable': object, 'ADJUST_FIELDS': vp_ns.get('ADJUST_FIELDS', ("brightness","contrast","saturation","hue","gamma")), 'AMOUNT_MAX': 100, 'PICTURE_MAX': 100, 'PICTURE_MIN': -100, 'VideoPicture': VPM, 'plain_number': plain_number})
for n in mpic_tree.body:
    if isinstance(n, ast.Assign):
        try:
            for t in n.targets:
                if isinstance(t, ast.Name): mp_ns[t.id] = ast.literal_eval(n.value)
        except Exception: pass
# Find top-level constants that are simple expressions (LUMA etc.)
for n in mpic_tree.body:
    if isinstance(n, ast.Assign):
        for t in n.targets:
            if isinstance(t, ast.Name) and t.id not in mp_ns:
                try: mp_ns[t.id] = eval(compile(ast.Expression(n.value), '<c>', 'eval'), mp_ns)
                except Exception: pass

mpic_fns = []
for n in mpic_tree.body:
    if isinstance(n, ast.FunctionDef):
        if is_pure_ast(n) and not {'QColor', 'QImage'}.intersection({x.id for x in ast.walk(n) if isinstance(x, ast.Name)}):
            mpic_fns.append((n.name, ast.unparse(n)))
print('mpv_player/picture.py pure fns extracted:', [x[0] for x in mpic_fns])
mpic_code = '\n\n'.join(seg for _, seg in mpic_fns)
# Check missing globals referenced in extracted functions; provide via lazy try in exec later
try:
    exec(compile(mpic_code, '<mpic>', 'exec'), mp_ns)
except Exception as e:
    print('mpic exec note:', e)

# Check shader method inside mpv_player/picture.py? `shader` listed at line 320 — inspect which are module-level vs inside class: our loop filtered isinstance(n, ast.FunctionDef) at top-level — `shader` top-level FunctionDef per AST print earlier!
print('mp_ns shader callable?', callable(mp_ns.get('shader')), 'properties callable?', callable(mp_ns.get('properties')))

# ---------------------------------------------------------------------------
# 3. deinterlace.py — full module body pure AST exec
# ---------------------------------------------------------------------------
di_src = (UP / 'gridplayer/mpv_player/deinterlace.py').read_text()
di_tree = ast.parse(di_src)
di_body = [n for n in di_tree.body if not isinstance(n, (ast.Import, ast.ImportFrom))]
di_ns = {'VideoDeinterlace': static.VideoDeinterlace, 'VideoDeinterlaceMode': static.VideoDeinterlaceMode, 'frozenset': frozenset, '__builtins__': __builtins__}
exec(compile(ast.Module(body=di_body, type_ignores=[]), '<di>', 'exec'), di_ns)

# ---------------------------------------------------------------------------
# 4. step_sizes.py — pure AST functions with stubbed PlaylistSettings & translate
# ---------------------------------------------------------------------------
st_src = (UP / 'gridplayer/utils/step_sizes.py').read_text()
st_tree = ast.parse(st_src)
st_body = [n for n in st_tree.body if isinstance(n, ast.FunctionDef) and n.name not in ('seek_step_label',)]
st_assigns = [n for n in st_tree.body if isinstance(n, ast.Assign)]
st_ns = {
    'math': math,
    'MAX_SCALE': static.MAX_SCALE, 'MIN_SCALE': static.MIN_SCALE,
    'translate': lambda _ctx, s: s,
    '__builtins__': __builtins__,
}
# seek_step_label calls seek_step_txt (kept seek_step_txt) so include label too safely with translate stub
st_body = [n for n in st_tree.body if isinstance(n, ast.FunctionDef)]
exec(compile(ast.Module(body=st_assigns + st_body, type_ignores=[]), '<st>', 'exec'), st_ns)
PL_STUB = {'values': {}}
st_ns['PlaylistSettings'] = lambda: types.SimpleNamespace(get=lambda k: PL_STUB['values'].get(k))

# ---------------------------------------------------------------------------
# 5. Pure helpers from video_parameters_view.py, video_parameters_playback.py, aspect_calc.py, video_block_picture.py
# ---------------------------------------------------------------------------
def extract_pure_fns(rel, names):
    src = (UP / rel).read_text()
    tree = ast.parse(src)
    out = []
    for n in tree.body:
        if isinstance(n, ast.FunctionDef) and n.name in names:
            if is_pure_ast(n):
                out.append(n)
            else:
                print(f'SKIPPED non-pure {rel}::{n.name}')
    return out

view_fns = extract_pure_fns('gridplayer/dialogs/video_parameters_view.py',
    ['transform_of', 'turned', 'flipped_parts', 'flipped', 'anchor_names', 'crop_sizes', '_cut'])
pb_fns = extract_pure_fns('gridplayer/dialogs/video_parameters_playback.py',
    ['go_to_of', 'loop_time_txt'])
as_fns = extract_pure_fns('gridplayer/utils/aspect_calc.py',
    ['parse_aspect_ratio', 'calc_ratio_crop', 'calc_shown_pixel_aspect'])
vpb_fns = extract_pure_fns('gridplayer/widgets/video_block_picture.py',
    ['picture_field_name', 'signed'])

helper_ns = dict(static.__dict__)
helper_ns.update({'math': math, 'Fraction': Fraction, 'NamedTuple': NamedTuple, 'round': round, 'min': min, 'max': max, 'abs': abs, 'int': int, 'float': float, 'str': str, 'bool': bool, 'len': len, 'sorted': sorted, 'enumerate': enumerate, 'range': range, 'tuple': tuple, 'list': list, 'dict': dict, 'set': set, 'frozenset': frozenset, 'isinstance': isinstance, 'getattr': getattr, '__builtins__': __builtins__})
helper_ns['translate'] = lambda _c, s: s
helper_ns['VideoPicture'] = VPM
helper_ns['plain_number'] = plain_number
helper_ns['ADJUST_FIELDS'] = vp_ns.get('ADJUST_FIELDS', ("brightness","contrast","saturation","hue","gamma"))
helper_ns['PICTURE_MIN'] = -100
helper_ns['PICTURE_MAX'] = 100

all_helper_fns = view_fns + pb_fns + as_fns + vpb_fns
# two passes so cross-calls resolve
for _ in range(2):
    for fn in all_helper_fns:
        try:
            exec(compile(ast.Module(body=[fn], type_ignores=[]), '<hf>', 'exec'), helper_ns)
        except Exception as e:
            print(f'helper exec skip {fn.name}: {e}')

# Filter out helper functions that NameError when called — wrap call safely in try except NameError at generation time (record only successful real executions!)
enum_table = {}
local_enums = [
    'VideoDeinterlace', 'VideoDeinterlaceMode', 'VideoCellViewMode', 'VideoTransform', 'VideoAnchor', 'PictureScaling',
    'VideoEndAction', 'ListEndAction', 'ListFailAction', 'FolderKinds', 'VideoInitialState', 'SeekPrecision',
    'AspectRatioPreset' if hasattr(static, 'AspectRatioPreset') else 'NOPE',
]
for name in dir(static):
    obj = getattr(static, name)
    if isinstance(obj, type) and issubclass(obj, Enum):
        if any(tok in name for tok in ('Video', 'List', 'Folder', 'Seek', 'Picture', 'End', 'Rate', 'Audio', 'Subtitle', 'Overlay', 'Grid', 'Unsaved')):
            enum_table[name] = ser(obj)

consts = {}
for name in ['MIN_RATE', 'MAX_RATE', 'MIN_SCALE', 'MAX_SCALE', 'NO_FILL_LIMIT', 'NO_CROP_RATIO', 'OWN_ASPECT_RATIO', 'MAX_LIST_FAIL_WAIT_SEC', 'MIN_LIST_FAIL_WAIT_SEC', 'SHIFT_STEP', 'ASPECT_RATIO_PRESETS', 'CROP_RATIO_PRESETS', 'ROTATION_TRANSFORMS', 'ASPECT_RATIO_MIN', 'ASPECT_RATIO_MAX', 'CHAPTER_TOLERANCE_MS']:
    if hasattr(static, name):
        consts[name] = ser(getattr(static, name))

# Build deinterlace exhaustive cases
d_cases = []
VDe = static.VideoDeinterlace
VDM = static.VideoDeinterlaceMode
for de in VDe:
    for mo in VDM:
        for has_auto in (True, False):
            for inter in (True, False):
                opts = di_ns['deinterlace_options'](de, mo, has_auto, inter)
                d_cases.append({
                    'deinterlace': ser(de), 'mode': ser(mo), 'has_auto': has_auto, 'is_interlaced': inter,
                    'options': ser(opts),
                    'field_pictures': {
                        'None': ser(di_ns['makes_field_pictures'](opts, None)),
                        'True': ser(di_ns['makes_field_pictures'](opts, True)),
                        'False': ser(di_ns['makes_field_pictures'](opts, False)),
                    }
                })

# unavailable_modes cases: provide abilities stub with available filter set per mode group
ALL_FILTERS = set()
for chain in di_ns['_MODE_FILTERS'].values():
    ALL_FILTERS |= di_ns['_filter_names'](chain)
unavail_cases = []
for drop_label, drop_set in [
    ('abilities_None', None),
    ('all_filters_present', ALL_FILTERS),
    ('MPVKit_missing_some', set(ALL_FILTERS) - {'fieldmatch', 'decimate', 'convolution'}),
    ('only_yadif_bwdif', {'yadif', 'bwdif'}),
    ('empty_filters', set()),
]:
    abilities = None if drop_set is None else types.SimpleNamespace(has_filters=lambda names, _s=drop_set: all(n in _s for n in names))
    unavail_cases.append({'label': drop_label, 'unavailable_modes': ser(di_ns['unavailable_modes'](abilities))})

# Hard asserts on deinterlace
assert di_ns['deinterlace_options'](VDe.AUTO, VDM.AUTO, True, True) == {'deinterlace': 'auto', 'vf': ''}
assert di_ns['deinterlace_options'](VDe.OFF, VDM.AUTO, True, True) == {'deinterlace': 'no', 'vf': ''}
assert len(d_cases) == len(VDe) * len(VDM) * 4
assert len(unavail_cases) == 5

# Picture property cases & mpv picture mapping cases
pic_kw_cases = []
# systematic boundary combinations
for b in (-100, -40, 0, 40, 100):
    pic_kw_cases.append({'brightness': b})
for c in (-100, -25, 0, 25, 100): pic_kw_cases.append({'contrast': c})
for s in (-100, -50, 0, 50, 100): pic_kw_cases.append({'saturation': s})
for h in (-100, -60, 0, 60, 100): pic_kw_cases.append({'hue': h})
for g in (-100, -50, 0, 50, 100): pic_kw_cases.append({'gamma': g})
for combo in [
    {'grayscale': True, 'saturation': 70},
    {'grayscale': True, 'sepia': True, 'saturation': 70, 'sepia_amount': 80},
    {'invert': True}, {'grayscale': True}, {'sepia': True, 'sepia_amount': 25}, {'sepia': True, 'sepia_amount': 100},
    {'posterize': True, 'posterize_levels': 2}, {'posterize': True, 'posterize_levels': 16}, {'posterize': True, 'posterize_levels': 8},
    {'sharpen': True, 'sharpen_amount': 100}, {'sharpen': True, 'sharpen_amount': 10},
    {'grain': True, 'grain_amount': 60}, {'grain': True, 'grain_amount': 5},
    {'sepia': True, 'posterize': True, 'posterize_levels': 5, 'sharpen': True, 'sharpen_amount': 75, 'grain': True, 'grain_amount': 40, 'grayscale': True},
    {'invert': True, 'grayscale': True, 'sepia': True, 'posterize': True, 'sharpen': True, 'grain': True},
    {'brightness': -35, 'contrast': 42, 'saturation': -18, 'hue': 77, 'gamma': 31, 'sepia': True, 'sepia_amount': 33},
]:
    pic_kw_cases.append(combo)

pic_prop_cases = []
pic_props_names = [n for n, _ in prop_defs]
for kw in pic_kw_cases:
    assert valid_pic_fields(kw), f'bad generated field kw {kw}'
    p = VPM(**kw)
    props_out = {pn: ser(getattr(p, pn)) for pn in pic_props_names}
    pic_prop_cases.append({'input': kw, 'properties': props_out})

# Now mpv picture properties() and filter/lavfi functions — inspect signatures via inspect module
import inspect
mpic_out_cases = []
missing_names = set()
for kw in pic_kw_cases:
    p = VPM(**kw)
    entry = {'input': kw}
    for fn_name in ('properties', 'sepia_share', 'grain_share', 'grain_variance', 'adjust_values', 'lavfi_filter', 'shader', '_lutyuv'):
        fn = mp_ns.get(fn_name)
        if fn is None or not callable(fn): continue
        try:
            sig = inspect.signature(fn)
            params = list(sig.parameters.values())
            # Supply args intelligently by parameter name
            args = []
            kwargs = {}
            for prm in params:
                if prm.kind in (inspect.Parameter.VAR_POSITIONAL, inspect.Parameter.VAR_KEYWORD): continue
                if prm.name in ('picture', 'pic', 'self', 'p'):
                    val = p
                elif prm.name in ('abilities', 'has_shaders'):
                    val = None
                elif prm.name in ('is_sw', 'sw'):
                    val = False
                elif prm.default is not inspect.Parameter.empty:
                    continue
                else:
                    missing_names.add((fn_name, prm.name))
                    raise KeyError(prm.name)
                if prm.kind == inspect.Parameter.KEYWORD_ONLY:
                    kwargs[prm.name] = val
                else:
                    args.append(val)
            res = fn(*args, **kwargs)
            entry[fn_name] = ser(res)
        except NameError as ne:
            missing_names.add((fn_name, str(ne)))
            entry[fn_name + '__error'] = f'NameError: {ne}'
        except KeyError:
            pass
        except Exception as e:
            entry[fn_name + '__errtype'] = type(e).__name__
    mpic_out_cases.append(entry)

print('mpic missing param names (informational):', sorted(missing_names)[:20])
# Filter mpic cases to non-error recorded entries — keep all keys that produced values
clean_mpic_cases = []
for e in mpic_out_cases:
    good = {k: v for k, v in e.items() if not k.endswith('__error') and not k.endswith('__errtype') and k != 'input'}
    if len(good) >= 2:
        clean_mpic_cases.append({'input': e['input'], 'outputs': good})
print('clean mpic cases with >=2 recorded outputs:', len(clean_mpic_cases))

# Picture helper functions from video_block_picture (picture_field_name, signed)
vbp_cases = []
for fld in list(vp_ns.get('ADJUST_FIELDS', ("brightness","contrast","saturation","hue","gamma"))) + list(vp_ns.get('EFFECT_FIELDS', ("invert","grayscale","sepia","posterize","sharpen","grain"))) + ["sepia_amount", "posterize_levels", "sharpen_amount", "grain_amount"]:
    for val in (0, -25, 25, 50, -100, 100):
        fn = helper_ns.get('picture_field_name')
        sg = helper_ns.get('signed')
        if fn:
            try:
                vbp_cases.append({'field': fld, 'value': val, 'picture_field_name': ser(fn(fld)) if val == 0 else None,
                                  'signed': ser(sg(val)) if sg else None})
            except Exception:
                pass
vbp_cases = [v for v in vbp_cases if v['picture_field_name'] is not None][:40]

# step_sizes seek_step_txt & zoom_stepped
seek_txt_cases = []
for ms in [0, 1, 10, 100, 250, 500, 999, 1000, 1250, 1500, 1999, 2000, 5000, 15000, 30000, 59999, 60000, 61000, 90000, 119000, 3600000, 3630000, 3661000, 7321500, -5000]:
    # compute via direct call — seek_step_txt accepts step_ms directly (no settings!)
    seek_txt_cases.append({'step_ms': ms, 'text': ser(st_ns['seek_step_txt'](ms))})

zoom_cases = []
for pct in [5, 10, 25]:
    for prop in [False, True]:
        for sc in [static.MIN_SCALE, 0.3, 1.0, 1.1, 1.33, 1.37, 2.0, 2.5, 3.7, 5.0, 9.5, static.MAX_SCALE]:
            for direction in [-1, 1]:
                PL_STUB['values'] = {'playlist/zoom_step': pct, 'playlist/zoom_proportional': prop}
                out = st_ns['zoom_stepped'](sc, direction)
                assert static.MIN_SCALE - 1e-9 <= out <= static.MAX_SCALE + 1e-9, f'zoom out of bounds {sc} {direction} -> {out}'
                zoom_cases.append({'zoom_step_percent': pct, 'zoom_proportional': prop, 'scale': sc, 'direction': direction, 'out_scale': ser(out)})

# Seek step ms via settings stub (proves seconds->ms round factor)
seek_ms_cases = []
for sec in [0.25, 0.5, 1.0, 1.5, 5.0, 7.25, 15.0, 30.0, 90.5]:
    row = {}
    for slot, key in [('short', 'playlist/seek_step_short'), ('medium', 'playlist/seek_step_medium'), ('long', 'playlist/seek_step_long')]:
        PL_STUB['values'] = {key: sec}
        row[slot] = ser(st_ns['seek_step_ms'](slot))
        row[slot + '_label'] = ser(st_ns['seek_step_label'](slot))
    seek_ms_cases.append({'settings_seconds': sec, 'result': row})

# Turn / flip / transform helpers
turn_cases = []
VideoTransform = static.VideoTransform
transform_names = [m.name for m in VideoTransform]
print('VideoTransform members:', transform_names)
for t_name in transform_names:
    t = getattr(VideoTransform, t_name)
    row = {'transform': t_name}
    for fn_n in ['transform_of', 'turned', 'flipped_parts', 'flipped']:
        fn = helper_ns.get(fn_n)
        if fn is None: continue
        try:
            sig = inspect.signature(fn)
            nargs = len([p for p in sig.parameters.values() if p.default is inspect.Parameter.empty and p.kind in (inspect.Parameter.POSITIONAL_ONLY, inspect.Parameter.POSITIONAL_OR_KEYWORD)])
            if nargs == 1:
                row[fn_n] = ser(fn(t))
            elif nargs == 2:
                vals = []
                for arg2 in [0, 1, True, 90]:
                    try: vals.append({str(arg2): ser(fn(t, arg2))})
                    except Exception: pass
                if vals: row[fn_n + '_with_second'] = vals[:4]
        except Exception as e:
            row[fn_n + '__err'] = type(e).__name__
    turn_cases.append(row)

# Explicit turn/flip composition cases for 2-arg functions discovered above
turn_grid_cases = []
for fn_n in ['turned', 'flipped', 'flipped_parts', 'transform_of']:
    fn = helper_ns.get(fn_n)
    if fn is None: continue
    try:
        sig = inspect.signature(fn)
        params = [p for p in sig.parameters.values() if p.kind in (inspect.Parameter.POSITIONAL_ONLY, inspect.Parameter.POSITIONAL_OR_KEYWORD)]
        print(f'{fn_n} params:', [p.name for p in params])
    except Exception: pass

# Build dedicated turn/flip grid once we inspect param names dynamically
for fn_n in ['turned', 'flipped']:
    fn = helper_ns.get(fn_n)
    if not fn: continue
    params = [p.name for p in inspect.signature(fn).parameters.values() if p.kind in (inspect.Parameter.POSITIONAL_ONLY, inspect.Parameter.POSITIONAL_OR_KEYWORD)]
    if len(params) < 2: continue
    for t in VideoTransform:
        for a in [0, 90, 180, 270]:
            row = {params[0]: t.value, params[1]: a}
            try:
                out = fn(t, a) if params[0].lower().startswith(('t', 'tr')) else fn(a, t)
                turn_grid_cases.append({'function': fn_n, 'arg0_name': params[0], 'arg1_name': params[1], 'transform': t.value, 'angle_or_flag': a, 'result': ser(out)})
            except Exception as e:
                # try swapped arg order
                try:
                    out = fn(a, t)
                    turn_grid_cases.append({'function': fn_n, 'arg_order': 'angle_first', 'angle_or_flag': a, 'transform': t.value, 'result': ser(out)})
                except Exception:
                    pass

# parse_aspect_ratio & calc_ratio_crop cases
aspect_parse_cases = []
if 'parse_aspect_ratio' in helper_ns:
    pa = helper_ns['parse_aspect_ratio']
    for s in ['4:3', '16:9', '16:10', '21:9', '2.35:1', '1:1', '16 : 9', '', None, '0:1', '16:0', 'abc', '-4:3', '4/3', '1.777', '1920:1080', ' 16:9 ']:
        try:
            v = pa(s) if s is not None else None
            if s is None:
                try: v = pa(None)
                except Exception as e: v = f'ERR:{type(e).__name__}'
            aspect_parse_cases.append({'input': s, 'output': ser(v) if not isinstance(v, str) or not str(v).startswith('ERR:') else v})
        except Exception as e:
            aspect_parse_cases.append({'input': s, 'error_type': type(e).__name__})

# playback go_to_of & loop_time_txt via simple stub objects
pb_helpers = []
for fn_n in ['go_to_of', 'loop_time_txt']:
    fn = helper_ns.get(fn_n)
    if not fn: continue
    try:
        params = list(inspect.signature(fn).parameters.values())
        pb_helpers.append((fn_n, [p.name for p in params]))
    except Exception: pass
print('playback helper param names:', pb_helpers)

out = {
    'upstream_commit': '0d395209d6a59a98c64019ab0fbe92d147602f83',
    'constants': consts,
    'enums': enum_table,
    'video_picture_schema': {
        'defaults': field_defaults,
        'ranges': field_ranges,
        'ADJUST_FIELDS': vp_ns.get('ADJUST_FIELDS'),
        'EFFECT_FIELDS': vp_ns.get('EFFECT_FIELDS'),
        'EFFECT_AMOUNTS': vp_ns.get('EFFECT_AMOUNTS'),
        'SHARPEN_MAX': vp_ns.get('SHARPEN_MAX'),
        'property_names': pic_props_names,
    },
    'deinterlace_cases': d_cases,
    'deinterlace_unavailable_cases': unavail_cases,
    'deinterlace_mode_filters': {k.value: v for k, v in di_ns['_MODE_FILTERS'].items()},
    'picture_property_cases': pic_prop_cases,
    'mpv_picture_output_cases': clean_mpic_cases,
    'seek_step_txt_cases': seek_txt_cases,
    'seek_step_ms_cases': seek_ms_cases,
    'zoom_stepped_cases': zoom_cases,
    'transform_turn_flip_cases': turn_cases,
    'turn_angle_cases': turn_grid_cases,
    'video_block_picture_cases': vbp_cases,
    'aspect_parse_cases': aspect_parse_cases,
}
OUT = UP.parent / 'np-view-playback-oracle'
OUT.mkdir(parents=True, exist_ok=True)
(OUT / 'oracle.json').write_text(json.dumps(out, indent=2, ensure_ascii=False, default=str) + '\n')
(OUT / 'README.md').write_text(
    "# Upstream View / Playback / Picture / Deinterlace golden oracle (Issues #18 and #16 seek labels)\n\n"
    "Source: `vzhd1701/gridplayer` commit `0d395209d6a59a98c64019ab0fbe92d147602f83`. Generated by `generate.py` via AST-extracting pure functions/properties/constants from upstream `models/video_picture.py`, `mpv_player/picture.py`, `mpv_player/deinterlace.py`, `utils/step_sizes.py`, `utils/aspect_calc.py`, `dialogs/video_parameters_view.py`, `dialogs/video_parameters_playback.py`, `widgets/video_block_picture.py` and pure enum/constant tables from `params/static.py` (no Qt, no Pydantic runtime, no libmpv, no user settings — zero Qt imports executed; `PlaylistSettings` replaced by in-memory dict stub, `translate` identity). Hard sanity asserts on `VideoPicture` saturation/grayscale/sepia rules, gamma/contrast math, deinterlace branch outputs, and zoom bounds were verified before writing.\n\n"
    "## Sections and field meanings\n"
    "- `constants`, `enums`: upstream static constants and exact enum member `.value` strings (serde string values must match these!).\n"
    "- `video_picture_schema`: exact field defaults, integer/bool types and min/max bounds (`brightness/contrast/saturation/hue/gamma` -100..100 default 0; amounts 1..100 default 50; `posterize_levels` 2..16 default 6; effects bool default false), plus `property_names` list matching `picture_property_cases.properties` keys (computed by verbatim upstream `@property` bodies — note `saturation_shown = -100` for grayscale WITHOUT sepia and keeps `saturation` when sepia is also on; `gamma_power = 1 / 8**(gamma/100)` etc.).\n"
    "- `deinterlace_cases`: exhaustive cross product of `VideoDeinterlace` × `VideoDeinterlaceMode` × `has_auto` (bool) × `is_interlaced` (bool) -> exact upstream `deinterlace_options(...)` dict (`deinterlace`, `vf` strings — note `vf` is `\"\"` on non-filter branches or `\"lavfi=[...]\"` on mode-filter branches) AND `makes_field_pictures(options, is_own_active)` for `is_own_active` in null/true/false.\n"
    "- `deinterlace_unavailable_cases`: `unavailable_modes(abilities)` when `abilities` is None or `abilities.has_filters(names)` checks membership in given simulated filter-name set — plus `deinterlace_mode_filters` mapping exact upstream `_MODE_FILTERS` filter chains by mode value so you can test `unavailable_modes` against your own filter table too.\n"
    "- `picture_property_cases`: input field overrides on `VideoPicture` defaults -> all computed property values.\n"
    "- `mpv_picture_output_cases`: recorded subset of pure functions from `mpv_player/picture.py` that had single picture-argument signature (keys in `outputs` name the upstream function such as `properties` or `sepia_share` — inspect `outputs` keys present per case and compare only keys listed in that case's `outputs` dict; also use `mpv_player/picture.py` source directly for shader/lavfi where those need multi-arg driver params).\n"
    "- `seek_step_txt_cases` / `seek_step_ms_cases` / `zoom_stepped_cases`: exact `step_sizes.py` behavior (seek steps stored in seconds in settings -> `round(sec*1000)` ms and labels e.g. `1m 30s` omitting `0s`; `zoom_stepped` ladder logic with 2-decimal clamp and `MAX_SCALE` off-rung edge!).\n"
    "- `transform_turn_flip_cases`, `turn_angle_cases`, `video_block_picture_cases`, `aspect_parse_cases`: exact turn/flip helper outputs, signed picture labels and `parse_aspect_ratio` results/errors (`error_type` key when upstream raised, e.g. `ValueError` — verify in Python case whether `error_type` or `output` key present).\n\n"
    "Copy `oracle.json` unchanged into `ext/player-core/tests/fixtures/view_playback/view_playback_oracle.json` (record SHA-256 in fixture README) and write non-vacuous Rust tests asserting counts and every recorded field.\n"
)
(OUT / 'generate.py').write_text(pathlib.Path(__file__).read_text())
print('ORACLE WRITTEN. Counts:', {
    k: len(out[k]) for k in ['deinterlace_cases', 'deinterlace_unavailable_cases', 'picture_property_cases', 'mpv_picture_output_cases', 'seek_step_txt_cases', 'seek_step_ms_cases', 'zoom_stepped_cases', 'transform_turn_flip_cases', 'turn_angle_cases', 'video_block_picture_cases', 'aspect_parse_cases']
})
