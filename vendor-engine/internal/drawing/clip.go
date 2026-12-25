// clip.go 块参照 XCLIP 裁剪：按 SPATIAL_FILTER 的 WORLD 裁剪多边形裁剪
// 展开后的图元（线段按边界求交分段，文字按插入点保留，实心填充按代表点）。
package drawing

import (
	"math"
	"sort"
)

func pointInPolyWorld(x, y float64, poly [][2]float64) bool {
	inside := false
	n := len(poly)
	if n < 3 {
		return true
	}
	j := n - 1
	for i := 0; i < n; i++ {
		xi, yi := poly[i][0], poly[i][1]
		xj, yj := poly[j][0], poly[j][1]
		if (yi > y) != (yj > y) {
			xx := (xj-xi)*(y-yi)/(yj-yi+1e-30) + xi
			if x < xx {
				inside = !inside
			}
		}
		j = i
	}
	return inside
}

func polyBounds(poly [][2]float64) (float64, float64, float64, float64) {
	minx, miny, maxx, maxy := poly[0][0], poly[0][1], poly[0][0], poly[0][1]
	for _, p := range poly[1:] {
		if p[0] < minx {
			minx = p[0]
		}
		if p[0] > maxx {
			maxx = p[0]
		}
		if p[1] < miny {
			miny = p[1]
		}
		if p[1] > maxy {
			maxy = p[1]
		}
	}
	return minx, miny, maxx, maxy
}

// clipSegmentPolyBox 将线段裁剪到简单多边形（包围盒由调用方预计算）。
func clipSegmentPolyBox(x1, y1, x2, y2 float64, poly [][2]float64, minx, miny, maxx, maxy float64) [][4]float64 {
	if len(poly) < 3 {
		return [][4]float64{{x1, y1, x2, y2}}
	}
	if math.Max(x1, x2) < minx || math.Min(x1, x2) > maxx ||
		math.Max(y1, y2) < miny || math.Min(y1, y2) > maxy {
		return nil
	}
	dx, dy := x2-x1, y2-y1
	ts := []float64{0, 1}
	n := len(poly)
	j := n - 1
	for i := 0; i < n; i++ {
		ax, ay := poly[j][0], poly[j][1]
		bx, by := poly[i][0], poly[i][1]
		ex, ey := bx-ax, by-ay
		den := dx*ey - dy*ex
		if math.Abs(den) > 1e-12 {
			t := ((ax-x1)*ey - (ay-y1)*ex) / den
			u := ((ax-x1)*dy - (ay-y1)*dx) / den
			if t > 0 && t < 1 && u >= -1e-9 && u <= 1+1e-9 {
				ts = append(ts, t)
			}
		}
		j = i
	}
	sort.Float64s(ts)
	var out [][4]float64
	for i := 0; i+1 < len(ts); i++ {
		t0, t1 := ts[i], ts[i+1]
		if t1-t0 < 1e-12 {
			continue
		}
		tm := (t0 + t1) * 0.5
		if pointInPolyWorld(x1+dx*tm, y1+dy*tm, poly) {
			out = append(out, [4]float64{x1 + dx*t0, y1 + dy*t0, x1 + dx*t1, y1 + dy*t1})
		}
	}
	return out
}

// ClipPrimitives 按 SPATIAL_FILTER 裁剪多边形过滤图元集合。
func ClipPrimitives(prims []Primitive, sf *SpatialFilter) []Primitive {
	if sf == nil || len(sf.ClipVerts) < 3 || len(prims) == 0 {
		return prims
	}
	poly := sf.ClipVerts
	minx, miny, maxx, maxy := polyBounds(poly)
	out := make([]Primitive, 0, len(prims))
	for _, p := range prims {
		switch p.Kind {
		case 0:
			if p.Kind0 == "SOLID" || p.Kind0 == "HATCH_SOLID" {
				// 实心填充：代表点在内则保留（边界形状复杂时不做严格切分）
				keep := false
				for _, s := range p.Strokes {
					if pointInPolyWorld((s.X1+s.X2)*0.5, (s.Y1+s.Y2)*0.5, poly) {
						keep = true
						break
					}
				}
				if keep {
					out = append(out, p)
				}
				continue
			}
			var segs []Stroke
			for _, s := range p.Strokes {
				for _, c := range clipSegmentPolyBox(s.X1, s.Y1, s.X2, s.Y2, poly, minx, miny, maxx, maxy) {
					segs = append(segs, Stroke{X1: c[0], Y1: c[1], X2: c[2], Y2: c[3]})
				}
			}
			if len(segs) > 0 {
				p.Strokes = segs
				out = append(out, p)
			}
		case 1:
			if pointInPolyWorld(p.Lb.X, p.Lb.Y, poly) {
				out = append(out, p)
			}
		}
	}
	return out
}
