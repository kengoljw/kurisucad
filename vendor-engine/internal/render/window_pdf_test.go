package render

import (
	"math"
	"testing"

	"github.com/unitedrhino/go-cad/internal/drawing"
)

// TestRenderPDFWindowPaperScale 覆盖当前视图/窗口 PDF 导出新增路径：
// 指定世界窗口 + 纸张毫米图幅 + 1:N 比例尺，校验页面尺寸、比例换算与
// 窗口中心对齐。
func TestRenderPDFWindowPaperScale(t *testing.T) {
	const tol = 0.05
	vp := drawing.Box2{MinX: 0, MinY: 0, MaxX: 100, MaxY: 100}
	opts := RenderOptions{
		Window:        &vp,
		PaperWidthMM:  210,
		PaperHeightMM: 297,
		ScaleDenom:    1,
	}
	pdf, err := RenderPDF(svgSynthDoc(), opts)
	if err != nil {
		t.Fatal(err)
	}
	pdfWellFormed(t, pdf)
	w, h := pdfMediaBoxOf(t, pdf)
	if math.Abs(w-210*pdfMM2PT) > tol || math.Abs(h-297*pdfMM2PT) > tol {
		t.Fatalf("MediaBox = %.2f×%.2f, want %.2f×%.2f", w, h, 210*pdfMM2PT, 297*pdfMM2PT)
	}

	// 1:N 精确换算：k = mm→pt / N；页面中心对齐窗口中心
	pw, ph, k, offX, offY := pdfPageLayoutFor(
		drawing.Box2{MinX: 1000, MinY: 2000, MaxX: 2000, MaxY: 3000},
		RenderOptions{PaperWidthMM: 420, PaperHeightMM: 297, ScaleDenom: 100},
	)
	if math.Abs(pw-420*pdfMM2PT) > 1e-6 || math.Abs(ph-297*pdfMM2PT) > 1e-6 {
		t.Fatalf("page = %.3f×%.3f", pw, ph)
	}
	if math.Abs(k-pdfMM2PT/100) > 1e-9 {
		t.Fatalf("k = %v, want %v", k, pdfMM2PT/100)
	}
	if math.Abs(offX-(-19500)) > 1e-6 || math.Abs(offY-(-12350)) > 1e-6 {
		t.Fatalf("off = (%.3f, %.3f), want (-19500, -12350)", offX, offY)
	}

	// 自动适配：窗口等比放入图幅并留 2% 边距
	pw, ph, k, offX, offY = pdfPageLayoutFor(
		drawing.Box2{MinX: 0, MinY: 0, MaxX: 420, MaxY: 297},
		RenderOptions{PaperWidthMM: 420, PaperHeightMM: 297},
	)
	if math.Abs(pw-420*pdfMM2PT) > 1e-6 || math.Abs(ph-297*pdfMM2PT) > 1e-6 {
		t.Fatalf("auto page = %.3f×%.3f", pw, ph)
	}
	if math.Abs(k-pdfMM2PT*0.98) > 1e-9 {
		t.Fatalf("auto k = %v, want %v", k, pdfMM2PT*0.98)
	}
	left, right := (0-offX)*k, (offX+pw/k-420)*k
	if left <= 0 || math.Abs(left-right) > 1e-6 {
		t.Fatalf("auto x margins = %.3f/%.3f, want centered > 0", left, right)
	}
	top, bottom := (0-offY)*k, (offY+ph/k-297)*k
	if top <= 0 || math.Abs(top-bottom) > 1e-6 {
		t.Fatalf("auto y margins = %.3f/%.3f, want centered > 0", top, bottom)
	}
}
