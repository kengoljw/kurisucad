package main

import (
	"testing"

	"github.com/unitedrhino/go-cad/internal/entity"
)

func TestIsPaperSpaceViewport(t *testing.T) {
	// 活动视口：ViewCtr 与 Center 相同（图纸空间坐标），ViewSize == Height（1:1）。
	active := &entity.EntViewport{}
	active.Center = entity.Point3{X: 1185.38, Y: -353.59}
	active.Width = 4323.8
	active.Height = 2032.1
	active.ViewCtr = entity.Point2{X: 1185.38, Y: -353.59}
	active.ViewSize = 2032.07
	if !isPaperSpaceViewport(active) {
		t.Fatalf("活动视口应被识别（ViewCtr==Center 且 ViewSize==Height）")
	}

	// 真实模型视口：ViewCtr 在模型空间（与 Center 量级相差甚远），
	// ViewSize 远大于 Height。
	real := &entity.EntViewport{}
	real.Center = entity.Point3{X: 445.30, Y: 204.79}
	real.Width = 287
	real.Height = 350
	real.ViewCtr = entity.Point2{X: 231830.60, Y: -85926.32}
	real.ViewSize = 17500.0
	if isPaperSpaceViewport(real) {
		t.Fatalf("真实模型视口不应被当作活动视口")
	}

	// ViewSize 与 Height 相等但 ViewCtr 不同（模型空间偏移）→ 真实视口。
	moved := &entity.EntViewport{}
	moved.Center = entity.Point3{X: 445.30, Y: 204.79}
	moved.Width = 287
	moved.Height = 350
	moved.ViewCtr = entity.Point2{X: 231830.60, Y: -85926.32}
	moved.ViewSize = 350.0
	if isPaperSpaceViewport(moved) {
		t.Fatalf("ViewCtr 与 Center 不同的视口不是活动视口")
	}

	// 非法尺寸不判定。
	zero := &entity.EntViewport{}
	if isPaperSpaceViewport(zero) {
		t.Fatalf("零尺寸视口不应被识别")
	}
}

func TestFilterLayoutEnts(t *testing.T) {
	active := &entity.EntViewport{}
	active.Handle = 0x1A162
	active.Center = entity.Point3{X: 1185.38, Y: -353.59}
	active.Width = 4323.8
	active.Height = 2032.1
	active.ViewCtr = entity.Point2{X: 1185.38, Y: -353.59}
	active.ViewSize = 2032.07

	real := &entity.EntViewport{}
	real.Handle = 0x1A166
	real.Center = entity.Point3{X: 445.30, Y: 204.79}
	real.Width = 287
	real.Height = 350
	real.ViewCtr = entity.Point2{X: 231830.60, Y: -85926.32}
	real.ViewSize = 17500.0

	line := &entity.EntLine{}
	line.Handle = 0x10

	got := filterLayoutEnts([]any{active, real, line})
	if len(got) != 2 {
		t.Fatalf("期望 2 个实体（活动视口被剔除），得到 %d", len(got))
	}
	if got[0] != real || got[1] != line {
		t.Fatalf("保留的实体顺序或内容不对：%#v", got)
	}
}
