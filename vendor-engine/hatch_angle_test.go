package cad

import (
	"bytes"
	"math"
	"strings"
	"testing"

	"github.com/unitedrhino/go-cad/internal/entity"
)

// TestDXFHatchAngleUnits DXF 组码 52/53 以度读写，模型侧统一为弧度
// （与 DWG 位流及渐变角度 460 一致），写回 DXF 应还原为度。
func TestDXFHatchAngleUnits(t *testing.T) {
	doc := dxfSyntheticDoc(t, `  0
HATCH
  5
70
100
AcDbEntity
  8
0
100
AcDbHatch
 10
0.0
 20
0.0
 30
0.0
  2
ANSI31
 70
     0
 71
     0
 91
        1
 92
        2
 72
        0
 73
        1
 93
        4
 10
0.0
 20
0.0
 10
10.0
 20
0.0
 10
10.0
 20
10.0
 10
0.0
 20
10.0
 97
        0
 75
     0
 76
     1
 52
30.0
 41
1.0
 77
     0
 78
     1
 53
75.0
 43
0.0
 44
0.0
 45
0.0
 46
3.0
 79
     0
`)
	h := dxfSyntheticByName(t, doc, "*entity.EntHatch").(*entity.EntHatch)
	if math.Abs(h.Angle-math.Pi/6) > 1e-9 {
		t.Fatalf("52 角度未转弧度: got %v", h.Angle)
	}
	if len(h.Deflines) != 1 || math.Abs(h.Deflines[0].Angle-5*math.Pi/12) > 1e-9 {
		t.Fatalf("53 角度未转弧度: %+v", h.Deflines)
	}
	var buf bytes.Buffer
	if err := WriteDXF(doc, &buf); err != nil {
		t.Fatalf("写出 DXF 失败: %v", err)
	}
	if !strings.Contains(buf.String(), "52") {
		t.Fatal("写出 DXF 缺少 HATCH 角度组码")
	}
	doc2, err := ParseDXF(buf.Bytes())
	if err != nil {
		t.Fatalf("回读 DXF 失败: %v", err)
	}
	h2 := dxfSyntheticByName(t, doc2, "*entity.EntHatch").(*entity.EntHatch)
	if math.Abs(h2.Angle-math.Pi/6) > 1e-6 {
		t.Fatalf("回读 52 弧度不一致: got %v", h2.Angle)
	}
	if len(h2.Deflines) != 1 || math.Abs(h2.Deflines[0].Angle-5*math.Pi/12) > 1e-6 {
		t.Fatalf("回读 53 弧度不一致: %+v", h2.Deflines)
	}
}
