package main

import (
	"testing"

	"github.com/unitedrhino/go-cad/internal/drawing"
	"github.com/unitedrhino/go-cad/internal/entity"
)

// TestAttribUsesAlignPoint 锁定 ATTRIB 的对齐点语义：
// 当 halign/valign 非 0 时，AutoCAD 以 AlignPt（组码 11/21）为对齐参考点，
// Insertion（10/20）只是边界角点。导出层若只用 Insertion，
// 右对齐/居中/底对齐的属性文字会整体错位（历史问题：
// "SCALE 1:40" 与 "立面图" 重叠、"2" 落到错误位置）。
func TestAttribUsesAlignPoint(t *testing.T) {
	doc := &drawing.Document{Attribs: make(map[uint64]*entity.EntAttrib)}

	a := &entity.EntAttrib{}
	a.Handle = 0x26473
	a.Text = "SCALE 1:40"
	a.Height = 3
	a.HAlign = 2 // 右对齐
	a.VAlign = 3 // 底对齐
	a.Insertion = entity.Point3{X: 821.54, Y: -681.33}
	a.AlignPt = &entity.Point2{X: 836.64, Y: -678.33}
	doc.Attribs[a.Handle] = a

	row := entityLine(a, map[uint64]int{}, nil, nil, doc)
	if row == nil {
		t.Fatalf("ATTRIB 应能导出为 text 行")
	}
	at, ok := row["at"].([]float64)
	if !ok || len(at) != 2 {
		t.Fatalf("at 应为 [x,y]，实际 %#v", row["at"])
	}
	if at[0] != 836.64 || at[1] != -678.33 {
		t.Fatalf("对齐文字应取 AlignPt，实际 at=%v", at)
	}
	if row["halign"] != uint16(2) || row["valign"] != uint16(3) {
		t.Fatalf("halign/valign 应原样导出，实际 %v/%v", row["halign"], row["valign"])
	}
}

// TestAttribFallsBackToInsertion halign/valign 均为 0 时以 Insertion 为准。
func TestAttribFallsBackToInsertion(t *testing.T) {
	doc := &drawing.Document{Attribs: make(map[uint64]*entity.EntAttrib)}

	a := &entity.EntAttrib{}
	a.Handle = 0x26474
	a.Text = "立面图"
	a.Height = 3.5
	a.Insertion = entity.Point3{X: 805.64, Y: -677.83}
	a.AlignPt = &entity.Point2{X: 999.0, Y: 999.0}
	doc.Attribs[a.Handle] = a

	row := entityLine(a, map[uint64]int{}, nil, nil, doc)
	at := row["at"].([]float64)
	if at[0] != 805.64 || at[1] != -677.83 {
		t.Fatalf("未设对齐时应取 Insertion，实际 at=%v", at)
	}
}

// TestAttribFitCentersOnSpan 锁定 halign=5（Fit）语义：文字在
// Insertion→AlignPt 跨度中心居中显示（立面索引符号里的数字/短横居半圆中央）。
func TestAttribFitCentersOnSpan(t *testing.T) {
	doc := &drawing.Document{Attribs: make(map[uint64]*entity.EntAttrib)}

	a := &entity.EntAttrib{}
	a.Handle = 0x26476
	a.Text = "2"
	a.Height = 4
	a.HAlign = 5 // Fit
	a.VAlign = 0
	a.Insertion = entity.Point3{X: 796.273, Y: -675.998}
	a.AlignPt = &entity.Point2{X: 801.073, Y: -675.998}
	doc.Attribs[a.Handle] = a

	row := entityLine(a, map[uint64]int{}, nil, nil, doc)
	at := row["at"].([]float64)
	if at[0] != 798.673 || at[1] != -675.998 {
		t.Fatalf("Fit 应居中于跨度中心，实际 at=%v", at)
	}
	if row["halign"] != uint16(1) {
		t.Fatalf("Fit 应输出 Center(1)，实际 %v", row["halign"])
	}
}

// TestTextFitCentersOnSpan 单行 TEXT 的 Fit 语义与 ATTRIB 一致。
func TestTextFitCentersOnSpan(t *testing.T) {
	doc := &drawing.Document{Attribs: make(map[uint64]*entity.EntAttrib)}

	tx := &entity.EntText{}
	tx.Handle = 0x26480
	tx.Text = "-"
	tx.Height = 3.5
	tx.HAlign = 5
	tx.VAlign = 0
	tx.Insertion = entity.Point3{X: 795.073, Y: -680.333}
	tx.AlignPt = &entity.Point2{X: 802.273, Y: -680.333}

	row := entityLine(tx, map[uint64]int{}, nil, nil, doc)
	at := row["at"].([]float64)
	if at[0] != 798.673 || at[1] != -680.333 {
		t.Fatalf("TEXT Fit 应居中于跨度，实际 at=%v", at)
	}
	if row["halign"] != uint16(1) {
		t.Fatalf("TEXT Fit 应输出 Center(1)，实际 %v", row["halign"])
	}
}

// TestTextAnchorFallbacks AlignPt 缺失时 Fit 应回退为左对齐而不错位。
func TestTextAnchorFallbacks(t *testing.T) {
	x, y, h := textAnchor(10, 20, nil, 5, 0)
	if x != 10 || y != 20 || h != 0 {
		t.Fatalf("Fit 无第二点应回退 Insertion+Left，实际 %v %v %v", x, y, h)
	}
	x, y, h = textAnchor(10, 20, nil, 0, 1)
	if x != 10 || y != 20 || h != 0 {
		t.Fatalf("未对齐文字应取 Insertion，实际 %v %v %v", x, y, h)
	}
}
