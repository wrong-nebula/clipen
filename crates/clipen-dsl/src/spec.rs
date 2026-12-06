//! Compact `Clipen-Pipe` v0.2 agent spec and GBNF grammar.

/// Compact agent-first language reference emitted by `clipen spec`.
pub const SPEC_TEXT: &str = r##"# Clipen-Pipe v0.6 (NURBS/Conics × Vector Design × CNC Drafting × .ai/.svg/PNG Trace)
Default coords: Illustrator/SVG (Y-down, top-left). Use coords("cad") for Y-up, origin("center") for centered.
Syntax: name = stage(args) | op(args) | ...   (math: + - * / sqrt sin cos tan abs min max pi tau deg rad)

## Directives
artboard(["name",] w=800, h=600, at=(0,0), units="px"|"mm"|"pt"|"in", bleed=0, bg="#ffffff"|"none")  // repeat for multi-artboard
coords("illustrator"|"cad")   origin("top_left"|"center")   units(...)   seed(42)   layer("name")   swatch("brand", "#38bdf8")   font("font.ttf"|"builtin")

## Draw Primitives (supports at=(x,y) or batch at=[(x,y), ...])
line(p0, p1, bothsides=false)               polyline([pts], closed=false)
curve_cp([pts], deg=3, corners=[], closed=) curve_through([pts], corners=[], closed=)
sketch([pts], tol=0.5, closed=false)        conic(p0, p1, apex, rho=0.5)
rect(w, h, r=0, at=)  rect_center(w,h,r=,at=)  rect_3pt(p0, p1, h, r=0)  squircle(w, h, n=4, at=)
poly(sides, r, mode="inscribed"|"circumscribed", rot=0, at=)  poly_edge(p0, p1, sides, flip=false)
star(points, r_outer, r_inner=, rot=0, at=) spiral(r0, r1, turns=3, reverse=false, at=)
circle(r= | d= | circumf=, at=)             circle_3pt(p1, p2, p3)  circle_tan(c1, r1, c2, r2, r, side=)
arc(center=, r= | rx=, ry=, start=, end= | sweep= | length=, rot=0)
arc_3pt(p1, p2, p3, style="start_on_end"|"start_end_on")  arc_cont(start, tan, end)
ellipse(rx, ry, rot=0, at=)                 ellipse_corners(p0, p1)  gear(teeth, module=2, pressure=20, at=)
slot(p0, p1, w=10)                          tangent_line(c1, r1, c2, r2, side="left"|"right"|"cross_left"|"cross_right")
text("TXT", size=24, at=, tracking=0, align="left"|"center"|"right", outlines=false, weight=1)
text_box("LONG TXT", w=160, size=14, leading=1.35, tracking=0, align=, outlines=true, at=)
text_on_path("TXT", curve, size=18, tracking=0, outlines=false, rigid=true)
dim_linear(p0, p1, offset=-14, arrow=3.5, size=7)  dim_radial(center, r, angle=-45)  dim_diameter(center, r, angle=-45)  dim_angle(v, p1, p2, r=22)
centermark(center, r, ext=3)  callout("M3 THRU", target=, elbow=, shoulder=22)  load("artwork.ai" | "icon.svg")  trace("logo.png", colors=4, tol=1.5)

## Pathfinder (10-mode), MoI3D Edits, Illustrator Warps, Repeats & Brushes
union(b, at=)  diff(b, at=)  minus_back(b)  intersect(b)  xor(b)  merge(b)  crop(b)  outline_edges(b)
fillet(sel, r, shape="circular"|"const_dist"|"g1"|"g2"|"g3"|"inverted", bulge=1.0)
chamfer(sel, d1, d2=)                       blend(other, cont="g1"|"g2"|"g3", bulge=1.0)
offset(d, join="round"|"sharp"|"bevel", trim=true, bothsides=false, capends=false)  inset(d)
expand_stroke(w=2, cap=, join=, dash=[])    stroke_profile([(t, wl, wr), ...])  dash_corners(dash=6, gap=4)
trim(cutters, keep="all"|"even"|"odd"|"longest")  extend(dist= | mutual=b)  join(b, tol=0.01)  separate()
rebuild(tol= | points= | break_angle=)      flow(base, target, stretch=true, rigid=false)
warp(style, bend=40, axis="horizontal"|"vertical", h=0, v=0)  // arc|arc_lower|arc_upper|arch|bulge|shell_lower|shell_upper|flag|wave|fish|rise|fisheye|inflate|squeeze|twist
repeat_grid(nx, ny, dx, dy, tile="grid"|"brick_row"|"brick_col"|"hex_row"|"hex_col", offset=0.5, flip_row=, flip_col=)
symmetry(angle=90, center=, clip=true)      align(mode="left"|"h_center"|"right"|"top"|"v_center"|"bottom"|"center", to=)
array_grid(nx, ny, dx, dy)  array_dir(dx, dy, n, mode=)  array_circular(n, center=, angle=360, radial_step=0)  array_curve(target, n= | dist=, rot=)
brush_calligraphic(angle=45, roundness=0.25, size=8)  brush_art(target, guides=(0.15,0.85))  brush_scatter(target, n=10, size=, scatter=, rot=)
scribble(angle=45, spacing=3.5, curviness=0.4, variation=1.5)  hatch(angle=45, spacing=4, cross=false)
transform_each(scale=, move=, rot=, reflect_x=, reflect_y=, random=, copies=)  tweak(h=3, v=3)
move(dx, dy)  rot(deg, pivot=)  scale(sx, sy=, pivot=)  mirror(x|y | p0, p1)
simplify(tol)  smooth(iter=2)  pucker_bloat(amt)  zig_zag(amp, ridges=4, smooth=false)  roughen(amp, detail=4)  blend_steps(other, steps=5)

## Appearance Stack, Perceptual/Freeform Paint, 16 Blend Modes & Queries
fill(paint, rule="nonzero"|"evenodd")  add_fill(paint)  // hex | oklch(l,c,h) | linear(p0,p1,c0,c1,interp="perceptual") | radial(c,r,c0,c1,focal=) | freeform([(x,y,col,spread),...])
stroke(color, width=1, cap=, join=, dash=[], align="center"|"inside"|"outside", arrow_start=, arrow_end=, arrow_scale=1)  add_stroke(...)
no_fill()  no_stroke()  opacity(0..1)  blend_mode("normal"|"multiply"|"screen"|"overlay"|"darken"|"lighten"|"color_dodge"|"color_burn"|"hard_light"|"soft_light"|"difference"|"exclusion"|"hue"|"saturation"|"color"|"luminosity")
clip(mask)  mask(shape, invert=false)  layer("name")  hide()  show()
clearance(a, b)  area(a)  length(a)  bbox(a)  contrast(c1, c2)
"##;

/// Exact GBNF grammar shipped in `grammar/clipen_pipe.gbnf`.
pub const GBNF_GRAMMAR: &str = include_str!("../../../grammar/clipen_pipe.gbnf");
