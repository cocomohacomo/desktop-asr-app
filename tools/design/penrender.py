"""pen.dev の .pen（JSON）の 1 フレームを、比較用の HTML へ近似して描く（アイコンは枠だけ）。
   python3 tools/design/penrender.py design/desktop-asr.pen "APP-01 Main Editor / Idle" out.html [dark]"""
import json, sys, html, copy

pen = json.load(open(sys.argv[1]))
target = sys.argv[2]
out = sys.argv[3]
MODE = sys.argv[4] if len(sys.argv) > 4 else "light"

ids = {}
def index(n):
    if isinstance(n, dict):
        if "id" in n:
            ids[n["id"]] = n
        for c in n.get("children", []) or []:
            index(c)
index(pen)
VARS = pen.get("variables", {})

def var(v, mode):
    if isinstance(v, str) and v.startswith("$"):
        d = VARS.get(v[1:])
        if d is None:
            return None
        val = d["value"]
        if isinstance(val, list):
            pick = [x["value"] for x in val if x.get("theme", {}).get("mode") == mode] or [val[0]["value"]]
            return pick[0]
        return val
    return v

FONTS = {"Noto Sans JP": "'Noto Sans CJK JP','Noto Sans JP',sans-serif",
         "Noto Sans Mono": "'Noto Sans Mono','Noto Sans Mono CJK JP',monospace"}

def px(v):
    return f"{v}px"

def pad(p, mode):
    p = var(p, mode)
    if isinstance(p, list):
        p = [var(x, mode) for x in p]
        return " ".join(px(x) for x in p)
    return px(p)

def resolve_ref(n, mode):
    comp = ids.get(n["ref"])
    if comp is None:
        return {"type": "frame", "name": "missing " + n["ref"]}
    if comp.get("type") == "variants":
        want = (n.get("variant") or {}).get("state", "default")
        kids = comp.get("children", [])
        pick = [k for k in kids if (k.get("reusable") or {}).get("state") == want] or kids[:1]
        comp = pick[0]
    node = copy.deepcopy(comp)
    for k, v in n.items():
        if k not in ("type", "ref", "id", "descendants", "variant", "reusable"):
            node[k] = v
    over = n.get("descendants") or {}
    def apply(m):
        for i, c in enumerate(m.get("children", []) or []):
            if c.get("id") in over:
                o = over[c["id"]]
                if "type" in o:
                    m["children"][i] = copy.deepcopy(o)
                    continue
                c.update(o)
            apply(c)
    apply(node)
    node.pop("reusable", None)
    return node

def render(n, parent_layout, parent_axis_main, mode):
    if n.get("enabled") is False:
        return ""
    t = n.get("type")
    if t == "ref":
        return render(resolve_ref(n, mode), parent_layout, parent_axis_main, mode)
    if t == "variants":
        kids = n.get("children", [])
        n = dict(kids[0]) if kids else n
        t = n.get("type")
    if n.get("theme"):
        mode = n["theme"].get("mode", mode)
    st = []
    absolute = parent_layout == "none" or n.get("layoutPosition") == "absolute"
    if absolute:
        st += ["position:absolute", f"left:{px(n.get('x', 0))}", f"top:{px(n.get('y', 0))}"]
    for dim, axis in (("width", "horizontal"), ("height", "vertical")):
        v = n.get(dim)
        if isinstance(v, (int, float)):
            st += [f"{dim}:{px(v)}", f"flex-shrink:0"]
        elif v == "fill_container":
            if not absolute and parent_axis_main == axis:
                st += ["flex:1 1 0", f"min-{dim}:0"]
            else:
                st += ["align-self:stretch"]
    op = n.get("opacity")
    if op is not None:
        st.append(f"opacity:{var(op, mode)}")
    cr = var(n.get("cornerRadius"), mode)
    if cr:
        st.append(f"border-radius:{pad(cr, mode) if isinstance(cr, list) else px(cr)}")
    if t == "ellipse":
        st.append("border-radius:50%")
    fill = var(n.get("fill"), mode)
    stroke = var(n.get("stroke"), mode)
    if t == "text":
        fam = var(n.get("fontFamily"), mode) or "Noto Sans JP"
        st += [f"color:{fill}" if isinstance(fill, str) else "",
               f"font-family:{FONTS.get(fam, repr(fam))}",
               f"font-size:{px(var(n.get('fontSize', 13), mode))}",
               f"font-weight:{var(n.get('fontWeight', 'normal'), mode)}"]
        lh = var(n.get("lineHeight"), mode)
        if lh:
            st.append(f"line-height:{lh}")
        if n.get("textGrowth") in ("fixed-width", "fixed-width-height"):
            st.append("white-space:pre-wrap;overflow-wrap:anywhere")
        else:
            st.append("white-space:pre")
        if n.get("textGrowth") == "fixed-width-height":
            st.append("overflow:hidden")
        return f'<div title="{html.escape(n.get("name",""))}" style="{";".join(s for s in st if s)}">{html.escape(str(n.get("content","")))}</div>'
    if t == "icon":
        size = n.get("width", 16)
        st += [f"width:{px(size)}", f"height:{px(n.get('height', size))}", "box-sizing:border-box",
               f"border:1.5px solid {fill if isinstance(fill, str) else '#888'}", "border-radius:3px", "flex-shrink:0"]
        return f'<div title="icon {html.escape(n.get("icon",""))}" style="{";".join(st)}"></div>'
    if isinstance(fill, str):
        st.append(f"background:{fill}")
    if isinstance(stroke, str):
        sw = n.get("strokeWidth", 1)
        if isinstance(sw, dict):
            for side, w in sw.items():
                st.append(f"border-{side}:{px(w)} {'dashed' if n.get('strokeDash') else 'solid'} {stroke}")
        else:
            st.append(f"border:{px(var(sw, mode))} {'dashed' if n.get('strokeDash') else 'solid'} {stroke}")
    st.append("box-sizing:border-box")
    if n.get("clip"):
        st.append("overflow:hidden")
    layout = n.get("layout", "horizontal" if t == "frame" else "none")
    if t == "frame" and layout != "none":
        st += ["display:flex", f"flex-direction:{'column' if layout == 'vertical' else 'row'}"]
        if n.get("gap") is not None:
            st.append(f"gap:{px(var(n['gap'], mode))}")
        ai = n.get("alignItems")
        st.append(f"align-items:{ {'center':'center','end':'flex-end','start':'flex-start'}.get(ai,'flex-start') }")
        jc = n.get("justifyContent")
        if jc:
            st.append(f"justify-content:{ {'space_between':'space-between','end':'flex-end','center':'center'}.get(jc,'flex-start') }")
    else:
        st.append("position:relative" if not absolute else "")
    if n.get("padding") is not None:
        st.append(f"padding:{pad(n['padding'], mode)}")
    axis = "vertical" if layout == "vertical" else "horizontal"
    inner = "".join(render(c, layout if t == "frame" else "none", axis, mode) for c in n.get("children", []) or [])
    return f'<div title="{html.escape(n.get("name",""))}" style="{";".join(s for s in st if s)}">{inner}</div>'

frame = next(n for n in ids.values() if n.get("name") == target)
body = render(dict(frame, x=0, y=0), "flex", "vertical", MODE)
open(out, "w").write(f'<!doctype html><meta charset="utf-8"><body style="margin:0">{body}</body>')
print(out, frame.get("width"), frame.get("height"))
