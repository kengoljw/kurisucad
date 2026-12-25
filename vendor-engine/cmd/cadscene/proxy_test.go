package main

import (
	"bytes"
	"encoding/binary"
	"math"
	"testing"

	"github.com/unitedrhino/go-cad/internal/entity"
)

func wRL(b *bytes.Buffer, v uint32) {
	var tmp [4]byte
	binary.LittleEndian.PutUint32(tmp[:], v)
	b.Write(tmp[:])
}

func wRD(b *bytes.Buffer, v float64) {
	var tmp [8]byte
	binary.LittleEndian.PutUint64(tmp[:], math.Float64bits(v))
	b.Write(tmp[:])
}

func w3(b *bytes.Buffer, x, y float64) {
	wRD(b, x)
	wRD(b, y)
	wRD(b, 0)
}

func chunk(typ uint32, payload []byte) []byte {
	var b bytes.Buffer
	wRL(&b, uint32(8+len(payload)))
	wRL(&b, typ)
	b.Write(payload)
	return b.Bytes()
}

func wrapStream(chunks ...[]byte) []byte {
	var body bytes.Buffer
	for _, c := range chunks {
		body.Write(c)
	}
	var out bytes.Buffer
	wRL(&out, uint32(8+body.Len()))
	wRL(&out, uint32(len(chunks)))
	out.Write(body.Bytes())
	return out.Bytes()
}

func TestProxyRowsDecodesCommonShapes(t *testing.T) {
	// 真彩色红 → 折线（3 点）→ 圆 → 文本
	var truec bytes.Buffer
	wRL(&truec, 0x0000FF) // RGB(255,0,0)

	var poly bytes.Buffer
	wRL(&poly, 3)
	w3(&poly, 0, 0)
	w3(&poly, 10, 0)
	w3(&poly, 10, 5)

	var circle bytes.Buffer
	w3(&circle, 20, 30)
	wRD(&circle, 5)
	w3(&circle, 0, 0) // normal (0,0,1) 简化

	var txt bytes.Buffer
	w3(&txt, 1, 2)
	w3(&txt, 0, 0)
	w3(&txt, 1, 0) // 方向 +X
	wRD(&txt, 3.5)
	wRD(&txt, 1)
	wRD(&txt, 0)
	txt.WriteString("天正")
	txt.WriteByte(0)
	for txt.Len()%4 != 0 {
		txt.WriteByte(0)
	}

	data := wrapStream(
		chunk(pxSubentTrue, truec.Bytes()),
		chunk(pxPolyline, poly.Bytes()),
		chunk(pxCircle, circle.Bytes()),
		chunk(pxText, txt.Bytes()),
	)
	p := &entity.EntProxyEntity{ProxyData: data}
	p.Handle = 0x1A
	rows, chunks := proxyRows(p, 2, "1A")
	if chunks != 4 {
		t.Fatalf("chunks = %d, want 4", chunks)
	}
	if len(rows) != 3 {
		t.Fatalf("rows = %d, want 3", len(rows))
	}
	if rows[0]["kind"] != "polyline" || rows[0]["layer"] != 2 {
		t.Fatalf("row0 = %v", rows[0])
	}
	if rows[1]["kind"] != "circle" {
		t.Fatalf("row1 = %v", rows[1])
	}
	if rows[2]["kind"] != "text" || rows[2]["text"] != "天正" {
		t.Fatalf("row2 = %v", rows[2])
	}
	col, ok := rows[0]["color"].([]int)
	if !ok || len(col) != 3 || col[0] != 255 || col[1] != 0 || col[2] != 0 {
		t.Fatalf("color = %v", rows[0]["color"])
	}
}

func TestProxyRowsResolvesAciSubentColor(t *testing.T) {
	var aci bytes.Buffer
	wRL(&aci, 1) // ACI 1 = red
	var line bytes.Buffer
	wRL(&line, 2)
	w3(&line, 0, 0)
	w3(&line, 4, 0)
	data := wrapStream(
		chunk(pxSubentColor, aci.Bytes()),
		chunk(pxPolyline, line.Bytes()),
	)
	rows, _ := proxyRows(&entity.EntProxyEntity{ProxyData: data}, 0, "2")
	if len(rows) != 1 {
		t.Fatalf("rows = %d, want 1", len(rows))
	}
	col, ok := rows[0]["color"].([]int)
	if !ok || len(col) != 3 || col[0] == 0 || col[1] != 0 || col[2] != 0 {
		t.Fatalf("ACI 1 should resolve to red, got %v", rows[0]["color"])
	}
}

func TestProxyRowsRejectsTruncated(t *testing.T) {
	rows, chunks := proxyRows(&entity.EntProxyEntity{ProxyData: []byte{1, 2, 3}}, 0, "1")
	if rows != nil || chunks != 0 {
		t.Fatalf("want nil/0, got %v/%d", rows, chunks)
	}
}
