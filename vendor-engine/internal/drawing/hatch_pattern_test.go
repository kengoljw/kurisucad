package drawing

import (
	"math"
	"testing"

	"github.com/unitedrhino/go-cad/internal/entity"
)

func squareLoop(x0, y0, x1, y1 float64) []entity.Point2 {
	return []entity.Point2{{X: x0, Y: y0}, {X: x1, Y: y0}, {X: x1, Y: y1}, {X: x0, Y: y1}}
}

func hatchWithLoops(loops ...[]entity.Point2) *entity.EntHatch {
	h := &entity.EntHatch{SolidFill: false, PatternType: 1}
	for _, l := range loops {
		h.Paths = append(h.Paths, entity.HatchPath{Points: l})
	}
	return h
}

func TestHatchPatternDeflineHorizontalDashes(t *testing.T) {
	h := hatchWithLoops(squareLoop(0, 0, 100, 100))
	h.Deflines = []entity.HatchDefLine{{
		Angle:  0,
		Pt0:    entity.Point2{X: 0, Y: 5},
		Offset: entity.Point2{X: 0, Y: 10},
		Dashes: []float64{20, -10},
	}}
	segs := HatchPatternStrokes(h)
	if len(segs) == 0 {
		t.Fatal("未生成图案线段")
	}
	// y=5..95 共 10 条水平线，每条 [0,20][30,50][60,80][90,100]
	if len(segs) != 40 {
		t.Fatalf("线段数=%d，期望 40", len(segs))
	}
	for _, s := range segs {
		if math.Abs(s.Y1-s.Y2) > 1e-9 {
			t.Fatalf("出现非水平线段: %+v", s)
		}
		if s.Y1 < 5-1e-9 || s.Y1 > 95+1e-9 {
			t.Fatalf("线段超出预期行范围: y=%v", s.Y1)
		}
		if s.X1 < -1e-9 || s.X2 > 100+1e-9 || s.X2 < s.X1 {
			t.Fatalf("线段超出边界: %+v", s)
		}
		if s.X2-s.X1 > 20+1e-9 {
			t.Fatalf("实段长度超过划线长度: %+v", s)
		}
	}
}

func TestHatchPatternEvenOddHole(t *testing.T) {
	h := hatchWithLoops(squareLoop(0, 0, 100, 100), squareLoop(20, 20, 80, 80))
	h.Deflines = []entity.HatchDefLine{{
		Angle:  0,
		Pt0:    entity.Point2{X: 0, Y: 10},
		Offset: entity.Point2{X: 0, Y: 25},
	}}
	segs := HatchPatternStrokes(h)
	// 水平线 y=10,35,60,85：35/60 被内孔挖空（各 2 段），10/85 整条 → 共 6 段
	if len(segs) != 6 {
		t.Fatalf("线段数=%d，期望 6（偶奇挖孔）", len(segs))
	}
	for _, s := range segs {
		if s.X2 > 100+1e-9 {
			t.Fatalf("线段超出外边界: %+v", s)
		}
		if s.Y1 > 20 && s.Y1 < 80 {
			// 孔洞高度范围内的线必须被挖空为 [0,20] 与 [80,100]
			if !(s.X2 <= 20+1e-9 || s.X1 >= 80-1e-9) {
				t.Fatalf("线段穿过孔洞: %+v", s)
			}
		}
	}
}

func TestHatchPatternVerticalAndDots(t *testing.T) {
	h := hatchWithLoops(squareLoop(0, 0, 100, 100))
	h.Deflines = []entity.HatchDefLine{{
		Angle:  math.Pi / 2,
		Pt0:    entity.Point2{X: 5, Y: 0},
		Offset: entity.Point2{X: 10, Y: 0},
		Dashes: []float64{0, -20},
	}}
	segs := HatchPatternStrokes(h)
	if len(segs) == 0 {
		t.Fatal("点状图案未生成线段")
	}
	for _, s := range segs {
		if math.Abs(s.X1-s.X2) > 1e-9 {
			t.Fatalf("点状图案应落在竖线上: %+v", s)
		}
		if s.Y2-s.Y1 > 5 {
			t.Fatalf("零长度划线应输出小点而非长段: %+v", s)
		}
		if s.X1 <= 0+1e-9 || s.X1 >= 100-1e-9 {
			t.Fatalf("竖线超出边界或落在边界上: x=%v", s.X1)
		}
	}
}

func TestHatchPatternFallbackNoDeflines(t *testing.T) {
	h := hatchWithLoops(squareLoop(0, 0, 10, 10))
	h.Name = "ANSI31"
	h.ScaleSpacing = 1
	segs := HatchPatternStrokes(h)
	if len(segs) == 0 {
		t.Fatal("无 deflines 时兜底应生成斜线")
	}
	for _, s := range segs {
		if s.X1 < -1e-6 || s.X1 > 10+1e-6 || s.Y1 < -1e-6 || s.Y1 > 10+1e-6 ||
			s.X2 < -1e-6 || s.X2 > 10+1e-6 || s.Y2 < -1e-6 || s.Y2 > 10+1e-6 {
			t.Fatalf("兜底线段超出边界: %+v", s)
		}
	}
}
