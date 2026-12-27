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
