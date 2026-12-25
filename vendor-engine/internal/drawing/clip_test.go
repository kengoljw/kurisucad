package drawing

import "testing"

// TestClipSegmentPolyConcave 验证凹多边形裁剪：框外线段丢弃、穿过凹口的
// 线段分成多段、完全在内保留。
func TestClipSegmentPolyConcave(t *testing.T) {
	// U 形凹多边形（开口向上）
	poly := [][2]float64{
		{0, 0}, {30, 0}, {30, 30}, {20, 30}, {20, 10},
		{10, 10}, {10, 30}, {0, 30},
	}
	minx, miny, maxx, maxy := polyBounds(poly)
	if minx != 0 || miny != 0 || maxx != 30 || maxy != 30 {
		t.Fatalf("bbox=%v %v %v %v", minx, miny, maxx, maxy)
	}
	// 水平线 y=5 完全在内部（穿过底部两柱与中间连接）
	segs := clipSegmentPolyBox(-5, 5, 35, 5, poly, minx, miny, maxx, maxy)
	if len(segs) != 1 || segs[0][0] != 0 || segs[0][2] != 30 {
		t.Fatalf("y=5 裁剪异常: %v", segs)
	}
	// 水平线 y=20 穿过 U 形凹口，应分成左右两段
	segs = clipSegmentPolyBox(-5, 20, 35, 20, poly, minx, miny, maxx, maxy)
	if len(segs) != 2 {
		t.Fatalf("y=20 应分两段，得到 %d: %v", len(segs), segs)
	}
	if segs[0][0] != 0 || segs[0][2] != 10 || segs[1][0] != 20 || segs[1][2] != 30 {
		t.Fatalf("y=20 分段位置异常: %v", segs)
	}
	// 完全在框外
	if segs = clipSegmentPolyBox(-10, 40, 40, 40, poly, minx, miny, maxx, maxy); len(segs) != 0 {
		t.Fatalf("框外线段应丢弃: %v", segs)
	}
}
