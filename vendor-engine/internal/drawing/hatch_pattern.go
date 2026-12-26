// hatch_pattern.go 图案填充（HATCH，非实心）的真实图案线生成。
//
// DWG/DXF 的 HATCH 图案定义线（deflines）已由 CAD 在保存时应用了
// 填充角度（52）与比例（41）：角度为绝对方向，偏移/划线长度为世界
// （实体）单位。因此这里直接按定义线生成平行的划线族，并用偶奇规则
// 裁剪到边界环内；不重复叠加 Angle/ScaleSpacing（仅无定义线的异常
// 样本才用它们做等距斜线兜底）。
package drawing

import (
	"math"
	"strings"

	"github.com/unitedrhino/go-cad/internal/entity"
)

const (
	hatchMaxStrokes = 50000 // 单个填充最多生成的线段数（防病态图案爆炸）
	hatchMaxLines   = 50000
	// 单条定义线扫描线数 × 边界顶点数上限：病态密集图案直接跳过
	hatchMaxWork = 50000000.0
)

// HatchPatternStrokes 生成图案填充的局部坐标线段（未应用实体变换）。
// 实心填充返回 nil，由调用方走实心环路径。
func HatchPatternStrokes(e *entity.EntHatch) []Stroke {
	if e.SolidFill {
		return nil
	}
	loops := make([][]entity.Point2, 0, len(e.Paths))
	for _, p := range e.Paths {
		if len(p.Points) >= 3 {
			loops = append(loops, p.Points)
		}
	}
	if len(loops) == 0 {
		return nil
	}
	defs := e.Deflines
	if len(defs) == 0 {
		defs = []entity.HatchDefLine{hatchFallbackDefline(e, loops)}
	}
	var out []Stroke
	for _, dl := range defs {
		if len(out) >= hatchMaxStrokes {
			break
		}
		appendDeflineStrokes(&out, loops, dl)
	}
	return out
}

// hatchFallbackDefline 无定义线时的兜底：按填充角度（AN 系列默认 45°）
// 与 3.175×比例的间距构造单族等距斜线。
func hatchFallbackDefline(e *entity.EntHatch, loops [][]entity.Point2) entity.HatchDefLine {
	ang := e.Angle
	if math.Abs(ang) < 1e-9 && strings.HasPrefix(strings.ToUpper(e.Name), "AN") {
		ang = math.Pi / 4
	}
	scale := math.Abs(e.ScaleSpacing)
	if scale < 0.05 {
		scale = 0.05
	}
	spacing := math.Max(3.175*scale, 0.05)
	sa, ca := math.Sincos(ang)
	return entity.HatchDefLine{
		Angle:  ang,
		Pt0:    entity.Point2{X: 0, Y: 0},
		Offset: entity.Point2{X: -sa * spacing, Y: ca * spacing},
	}
}

func appendDeflineStrokes(out *[]Stroke, loops [][]entity.Point2, dl entity.HatchDefLine) {
	sa, ca := math.Sincos(dl.Angle)
	// 扫描坐标：u 沿定义线方向 d=(ca,sa)，v 沿法线 n=(-sa,ca)。
	toUV := func(p entity.Point2) entity.Point2 {
		return entity.Point2{X: p.X*ca + p.Y*sa, Y: -p.X*sa + p.Y*ca}
	}
	fromUV := func(u, v float64) entity.Point2 {
		return entity.Point2{X: u*ca - v*sa, Y: u*sa + v*ca}
	}
	perp := dl.Offset.X*(-sa) + dl.Offset.Y*ca
	if math.Abs(perp) < 1e-12 {
		return
	}
	uvLoops := make([][]entity.Point2, 0, len(loops))
	vmin, vmax := math.Inf(1), math.Inf(-1)
	for _, l := range loops {
		uv := make([]entity.Point2, 0, len(l))
		for _, p := range l {
			q := toUV(p)
			uv = append(uv, q)
			if q.Y < vmin {
				vmin = q.Y
			}
			if q.Y > vmax {
				vmax = q.Y
			}
		}
		uvLoops = append(uvLoops, uv)
	}
	if !isFinite(vmin) || !isFinite(vmax) {
		return
	}
	p0v := dl.Pt0.X*(-sa) + dl.Pt0.Y*ca
	// v_k = p0v + k*perp ∈ [vmin, vmax]
	k0 := math.Ceil((vmin - p0v) / perp)
	k1 := math.Floor((vmax - p0v) / perp)
	if perp < 0 {
		k0, k1 = math.Ceil((vmax-p0v)/perp), math.Floor((vmin-p0v)/perp)
	}
	if k0 > k1 {
		return
	}
	edgeTotal := 0
	for _, l := range loops {
		edgeTotal += len(l)
	}
	if (k1-k0+1)*float64(edgeTotal) > hatchMaxWork {
		return
	}
	if k1-k0 > hatchMaxLines {
		k1 = k0 + hatchMaxLines
	}
	for k := k0; k <= k1; k++ {
		if len(*out) >= hatchMaxStrokes {
			return
		}
		ox := dl.Pt0.X + k*dl.Offset.X
		oy := dl.Pt0.Y + k*dl.Offset.Y
		v := -ox*sa + oy*ca
		u0 := ox*ca + oy*sa
		// 偶奇求交：扫描线 v 与全部边界边求 u 交点并排序配对
		xs := make([]float64, 0, 16)
		for _, l := range uvLoops {
			n := len(l)
			for i := 0; i < n; i++ {
				a := l[i]
				b := l[(i+1)%n]
				if (a.Y <= v && b.Y > v) || (b.Y <= v && a.Y > v) {
					t := (v - a.Y) / (b.Y - a.Y)
					xs = append(xs, a.X+t*(b.X-a.X))
				}
			}
		}
		if len(xs) < 2 {
			continue
		}
		sortFloats(xs)
		for i := 0; i+1 < len(xs); i += 2 {
			a, b := xs[i], xs[i+1]
			if b-a <= 1e-9 {
				continue
			}
			if len(dl.Dashes) == 0 {
				pA := fromUV(a, v)
				pB := fromUV(b, v)
				*out = append(*out, Stroke{X1: pA.X, Y1: pA.Y, X2: pB.X, Y2: pB.Y})
				if len(*out) >= hatchMaxStrokes {
					return
				}
				continue
			}
			appendDashStrokes(out, dl.Dashes, a, b, u0, v, fromUV)
			if len(*out) >= hatchMaxStrokes {
				return
			}
		}
	}
}

func appendDashStrokes(out *[]Stroke, dashes []float64, a, b, u0, v float64, fromUV func(u, v float64) entity.Point2) {
	period := 0.0
	for _, d := range dashes {
		period += math.Abs(d)
	}
	if period <= 1e-12 || b <= a {
		return
	}
	dotLen := math.Max(period*0.02, 1e-9)
	c0 := int64(math.Floor((a - u0) / period))
	c1 := int64(math.Ceil((b - u0) / period))
	if c1-c0 > hatchMaxLines {
		c1 = c0 + hatchMaxLines
	}
	for c := c0; c <= c1; c++ {
		pos := u0 + float64(c)*period
		for _, d := range dashes {
			if len(*out) >= hatchMaxStrokes {
				return
			}
			switch {
			case d > 0:
				s, e := math.Max(pos, a), math.Min(pos+d, b)
				if e > s+1e-12 {
					pA, pB := fromUV(s, v), fromUV(e, v)
					*out = append(*out, Stroke{X1: pA.X, Y1: pA.Y, X2: pB.X, Y2: pB.Y})
				}
				pos += d
			case d == 0:
				s, e := math.Max(pos, a), math.Min(pos+dotLen, b)
				if e > s {
					pA, pB := fromUV(s, v), fromUV(e, v)
					*out = append(*out, Stroke{X1: pA.X, Y1: pA.Y, X2: pB.X, Y2: pB.Y})
				}
			default:
				pos += -d
			}
		}
	}
}

func isFinite(v float64) bool { return !math.IsNaN(v) && !math.IsInf(v, 0) }

// sortFloats 插入排序（交点数量通常很小，避免 sort 包开销）。
func sortFloats(a []float64) {
	for i := 1; i < len(a); i++ {
		v := a[i]
		j := i - 1
		for j >= 0 && a[j] > v {
			a[j+1] = a[j]
			j--
		}
		a[j+1] = v
	}
}
