// proxy.go 解析 PROXY_ENTITY 的代理图形流（ODA 规范第 29 章，分块格式），
// 把天正/浩辰等第三方对象保存的只读预览几何转成普通实体行，
// 供 Rust 端按普通图层颜色绘制。
//
// 流结构：RL total + RL count，随后每个 chunk：RL size（含 8 字节头）+ RL type + payload。
// 参考 LibreDWG src/dwg.c 的 dwg_proxy_graphics / gfx_decode_chunk（同格式，独立实现）。
package main

import (
	"encoding/binary"
	"encoding/json"
	"math"
	"strings"
	"unicode/utf16"
	"unicode/utf8"

	"github.com/unitedrhino/go-cad/internal/drawing"
	"github.com/unitedrhino/go-cad/internal/entity"
	"golang.org/x/text/encoding/simplifiedchinese"
)

// 代理图形 chunk 类型（Dwg_Proxy_Graphic_Type）。
const (
	pxExtents        = 1
	pxCircle         = 2
	pxCircle3pt      = 3
	pxCircularArc    = 4
	pxCircularArc3pt = 5
	pxPolyline       = 6
	pxPolygon        = 7
	pxText           = 10
	pxText2          = 11
	pxXline          = 12
	pxRay            = 13
	pxSubentColor    = 14
	pxSubentLayer    = 16
	pxSubentLinetype = 18
	pxSubentMarker   = 19
	pxSubentFill     = 20
	pxSubentTrue     = 22
	pxSubentLnWeight = 23
	pxSubentLtScale  = 24
	pxSubentThick    = 25
	pxSubentPlst     = 26
	pxPushClip       = 27
	pxPopClip        = 28
	pxPushModelXF    = 29
	pxPushModelXF2   = 30
	pxPopModelXF     = 31
	pxPolylineNormal = 32
	pxUtext          = 36
	pxUtext2         = 38
)

type pxReader struct {
	b   []byte
	pos int
}

func (r *pxReader) need(n int) bool {
	return n >= 0 && r.pos >= 0 && r.pos+n <= len(r.b)
}

func (r *pxReader) rl() (uint32, bool) {
	if !r.need(4) {
		return 0, false
	}
	v := binary.LittleEndian.Uint32(r.b[r.pos : r.pos+4])
	r.pos += 4
	return v, true
}

func (r *pxReader) rd() (float64, bool) {
	if !r.need(8) {
		return 0, false
	}
	v := binary.LittleEndian.Uint64(r.b[r.pos : r.pos+8])
	r.pos += 8
	return math.Float64frombits(v), true
}

func (r *pxReader) p3() (x, y float64, ok bool) {
	x, ok = r.rd()
	if !ok {
		return
	}
	y, ok = r.rd()
	if !ok {
		return
	}
	if _, ok = r.rd(); !ok { // z 忽略
		return
	}
	return
}

type pxPoint struct{ X, Y float64 }

func (r *pxReader) points() ([]pxPoint, bool) {
	n, ok := r.rl()
	if !ok {
		return nil, false
	}
	if n > uint32(len(r.b)/24+1) {
		return nil, false
	}
	pts := make([]pxPoint, 0, n)
	for i := uint32(0); i < n; i++ {
		x, y, ok := r.p3()
		if !ok {
			return nil, false
		}
		pts = append(pts, pxPoint{x, y})
	}
	return pts, true
}

// fixText 把可能为 GBK 码页字节的 Go 字符串转成合法 UTF-8。
func fixText(s string) string {
	if utf8.ValidString(s) {
		return s
	}
	return pxDecodeString([]byte(s))
}

func pxDecodeString(b []byte) string {
	if len(b) == 0 {
		return ""
	}
	if utf8.Valid(b) {
		return string(b)
	}
	if out, err := simplifiedchinese.GBK.NewDecoder().Bytes(b); err == nil {
		return string(out)
	}
	return strings.ToValidUTF8(string(b), "?")
}

// ps：以 0 结尾、按 4 字节对齐的码页字符串。
func (r *pxReader) ps() (string, bool) {
	start := r.pos
	for r.pos < len(r.b) && r.b[r.pos] != 0 {
		r.pos++
	}
	if r.pos >= len(r.b) {
		return "", false
	}
	raw := r.b[start:r.pos]
	r.pos++ // 跳过 0
	r.pos = (r.pos + 3) &^ 3
	if r.pos > len(r.b) {
		r.pos = len(r.b)
	}
	return pxDecodeString(raw), true
}

// pus：UTF-16LE、以双 0 结尾、按 4 字节对齐。
func (r *pxReader) pus() (string, bool) {
	start := r.pos
	n := 0
	for {
		if !r.need(2*n + 2) {
			return "", false
		}
		if r.b[r.pos+2*n] == 0 && r.b[r.pos+2*n+1] == 0 {
			break
		}
		n++
	}
	u16 := make([]uint16, n)
	for i := 0; i < n; i++ {
		u16[i] = binary.LittleEndian.Uint16(r.b[start+2*i : start+2*i+2])
	}
	r.pos += 2*n + 2
	r.pos = (r.pos + 3) &^ 3
	if r.pos > len(r.b) {
		r.pos = len(r.b)
	}
	return string(utf16.Decode(u16)), true
}

type pxState struct {
	hasColor bool
	r, g, b  uint8
}

func (s *pxState) colorField() map[string]any {
	if !s.hasColor {
		return nil
	}
	return map[string]any{"color": []int{int(s.r), int(s.g), int(s.b)}}
}

func handleHex(h uint64) string {
	b, _ := json.Marshal(h)
	_ = b
	const digits = "0123456789ABCDEF"
	if h == 0 {
		return "0"
	}
	var buf [16]byte
	i := len(buf)
	for h > 0 {
		i--
		buf[i] = digits[h&0xF]
		h >>= 4
	}
	return string(buf[i:])
}

func addColor(row map[string]any, st *pxState) map[string]any {
	if row == nil {
		return nil
	}
	if st.hasColor {
		row["color"] = []int{int(st.r), int(st.g), int(st.b)}
	}
	return row
}

// proxyRows 解码代理实体图形；返回普通实体行与成功解码的 chunk 数。
func proxyRows(p *entity.EntProxyEntity, layer int, handle string) (rows []map[string]any, chunks int) {
	data := p.ProxyData
	if len(data) == 0 && p.Head != nil {
		data = p.Head.Preview
	}
	if len(data) < 8 {
		return nil, 0
	}
	total := int(binary.LittleEndian.Uint32(data[0:4]))
	count := int(binary.LittleEndian.Uint32(data[4:8]))
	if total > len(data) {
		total = len(data)
	}
	if total < 8 {
		total = len(data)
	}
	if count > (total-8)/8+1 {
		count = (total - 8) / 8
	}
	st := &pxState{}
	off := 8
	for i := 0; i < count && off+8 <= total; i++ {
		size := int(binary.LittleEndian.Uint32(data[off : off+4]))
		typ := binary.LittleEndian.Uint32(data[off+4 : off+8])
		if size < 8 || off+size > total {
			break
		}
		r := &pxReader{b: data[off+8 : off+size]}
		rows = append(rows, decodeProxyChunk(typ, r, layer, handle, st)...)
		chunks++
		off += size
	}
	return rows, chunks
}

func baseRow(kind string, layer int, handle string) map[string]any {
	return map[string]any{
		"type": "entity", "kind": kind, "layer": layer, "handle": handle,
	}
}

func decodeProxyChunk(typ uint32, r *pxReader, layer int, handle string, st *pxState) []map[string]any {
	switch typ {
	case pxExtents:
		return nil // 包围盒不是图元
	case pxXline, pxRay:
		return nil // 无限线不画
	case pxCircle:
		x, y, ok := r.p3()
		if !ok {
			return nil
		}
		rad, ok := r.rd()
		if !ok || rad <= 0 {
			return nil
		}
		row := baseRow("circle", layer, handle)
		row["center"] = []float64{x, y}
		row["r"] = rad
		return []map[string]any{addColor(row, st)}
	case pxCircle3pt:
		x1, y1, ok1 := r.p3()
		x2, y2, ok2 := r.p3()
		x3, y3, ok3 := r.p3()
		if !ok1 || !ok2 || !ok3 {
			return nil
		}
		cx, cy, rad, ok := circumcircle(x1, y1, x2, y2, x3, y3)
		if !ok {
			return nil
		}
		row := baseRow("circle", layer, handle)
		row["center"] = []float64{cx, cy}
		row["r"] = rad
		return []map[string]any{addColor(row, st)}
	case pxCircularArc:
		x, y, ok := r.p3()
		if !ok {
			return nil
		}
		rad, ok := r.rd()
		if !ok || rad <= 0 {
			return nil
		}
		if _, _, ok = r.p3(); !ok { // normal
			return nil
		}
		dx, dy, ok := r.p3()
		if !ok {
			return nil
		}
		sweep, ok := r.rd()
		if !ok {
			return nil
		}
		if _, ok = r.rl(); !ok { // arc_type
			return nil
		}
		a0 := math.Atan2(dy, dx)
		var lo, hi float64
		if sweep >= 0 {
			lo, hi = a0, a0+sweep
		} else {
			lo, hi = a0+sweep, a0
		}
		row := baseRow("arc", layer, handle)
		row["center"] = []float64{x, y}
		row["r"] = rad
		row["a0"] = lo
		row["a1"] = hi
		return []map[string]any{addColor(row, st)}
	case pxCircularArc3pt:
		x1, y1, ok1 := r.p3()
		x2, y2, ok2 := r.p3()
		x3, y3, ok3 := r.p3()
		if !ok1 || !ok2 || !ok3 {
			return nil
		}
		_, _ = r.rl() // arc_type
		cx, cy, rad, ok := circumcircle(x1, y1, x2, y2, x3, y3)
		if !ok {
			return nil
		}
		a1 := math.Atan2(y1-cy, x1-cx)
		a2 := math.Atan2(y2-cy, x2-cx)
		a3 := math.Atan2(y3-cy, x3-cx)
		_ = a2
		cross := (x2-x1)*(y3-y2) - (y2-y1)*(x3-x2)
		var lo, hi float64
		if cross >= 0 { // p1→p2→p3 逆时针
			lo, hi = a1, a3
			for hi <= lo {
				hi += 2 * math.Pi
			}
		} else { // 顺时针：反向 p3→p2→p1 即逆时针
			lo, hi = a3, a1
			for hi <= lo {
				hi += 2 * math.Pi
			}
		}
		row := baseRow("arc", layer, handle)
		row["center"] = []float64{cx, cy}
		row["r"] = rad
		row["a0"] = lo
		row["a1"] = hi
		return []map[string]any{addColor(row, st)}
	case pxPolyline, pxPolygon, pxPolylineNormal:
		pts, ok := r.points()
		if !ok || len(pts) < 2 {
			return nil
		}
		arr := make([][]float64, 0, len(pts))
		for _, p := range pts {
			arr = append(arr, []float64{p.X, p.Y})
		}
		row := baseRow("polyline", layer, handle)
		row["closed"] = typ == pxPolygon
		row["pts"] = arr
		row["bulges"] = []float64{}
		return []map[string]any{addColor(row, st)}
	case pxText, pxUtext:
		x, y, ok := r.p3()
		if !ok {
			return nil
		}
		if _, _, ok = r.p3(); !ok { // normal
			return nil
		}
		dx, dy, ok := r.p3()
		if !ok {
			return nil
		}
		h, ok := r.rd()
		if !ok {
			return nil
		}
		if _, ok = r.rd(); !ok { // width factor
			return nil
		}
		if _, ok = r.rd(); !ok { // oblique
			return nil
		}
		var txt string
		if typ == pxUtext {
			txt, ok = r.pus()
		} else {
			txt, ok = r.ps()
		}
		if !ok || txt == "" {
			return nil
		}
		return []map[string]any{addColor(textRow(layer, handle, txt, x, y, h, math.Atan2(dy, dx)), st)}
	case pxText2, pxUtext2:
		x, y, ok := r.p3()
		if !ok {
			return nil
		}
		if _, _, ok = r.p3(); !ok {
			return nil
		}
		dx, dy, ok := r.p3()
		if !ok {
			return nil
		}
		var txt string
		if typ == pxUtext2 {
			txt, ok = r.pus()
		} else {
			txt, ok = r.ps()
		}
		if !ok {
			return nil
		}
		if _, ok = r.rl(); !ok {
			return nil
		}
		if _, ok = r.rl(); !ok {
			return nil
		}
		h, ok := r.rd()
		if !ok {
			return nil
		}
		if _, ok = r.rd(); !ok {
			return nil
		}
		if _, ok = r.rd(); !ok {
			return nil
		}
		if _, ok = r.rd(); !ok {
			return nil
		}
		if txt == "" {
			return nil
		}
		return []map[string]any{addColor(textRow(layer, handle, txt, x, y, h, math.Atan2(dy, dx)), st)}
	case pxSubentColor:
		v, ok := r.rl()
		if ok && v > 0 && v < 256 {
			if cr, cg, cb, ok := drawing.AciColor(uint16(v), true); ok {
				st.hasColor = true
				st.r, st.g, st.b = cr, cg, cb
			} else {
				st.hasColor = false
			}
		}
		return nil
	case pxSubentTrue:
		v, ok := r.rl()
		if ok {
			st.hasColor = true
			st.r = uint8(v & 0xFF)
			st.g = uint8((v >> 8) & 0xFF)
			st.b = uint8((v >> 16) & 0xFF)
			if st.r == 0 && st.g == 0 && st.b == 0 {
				st.hasColor = false
			}
		}
		return nil
	case pxSubentLayer, pxSubentLinetype, pxSubentMarker, pxSubentFill, pxSubentLnWeight:
		_, _ = r.rl()
		return nil
	case pxSubentLtScale, pxSubentThick:
		_, _ = r.rd()
		return nil
	case pxSubentPlst:
		_, _ = r.rl()
		_, _ = r.rl()
		return nil
	case pxPopClip, pxPopModelXF:
		return nil
	case pxPushModelXF, pxPushModelXF2:
		for i := 0; i < 16; i++ {
			_, _ = r.rd()
		}
		return nil
	case pxPushClip:
		// normal(3RD) + origin(3RD) + count + points(2RD each) + 2 matrices + flags/values
		if _, _, ok := r.p3(); !ok {
			return nil
		}
		if _, _, ok := r.p3(); !ok {
			return nil
		}
		n, ok := r.rl()
		if !ok || n > uint32(len(r.b)/16+1) {
			return nil
		}
		for i := uint32(0); i < n; i++ {
			_, _ = r.rd()
			_, _ = r.rd()
		}
		for i := 0; i < 32; i++ {
			_, _ = r.rd()
		}
		_, _ = r.rl()
		_, _ = r.rl()
		_, _ = r.rd()
		_, _ = r.rd()
		_, _ = r.rl()
		return nil
	default:
		return nil
	}
}

func textRow(layer int, handle, text string, x, y, h, rot float64) map[string]any {
	row := baseRow("text", layer, handle)
	row["text"] = text
	row["at"] = []float64{x, y}
	row["h"] = h
	row["rot"] = rot
	row["halign"] = 0
	row["valign"] = 0
	row["style"] = ""
	return row
}

func circumcircle(x1, y1, x2, y2, x3, y3 float64) (cx, cy, r float64, ok bool) {
	d := 2 * (x1*(y2-y3) + x2*(y3-y1) + x3*(y1-y2))
	if math.Abs(d) < 1e-12 {
		return 0, 0, 0, false
	}
	a := x1*x1 + y1*y1
	b := x2*x2 + y2*y2
	c := x3*x3 + y3*y3
	cx = (a*(y2-y3) + b*(y3-y1) + c*(y1-y2)) / d
	cy = (a*(x3-x2) + b*(x1-x3) + c*(x2-x1)) / d
	r = math.Hypot(x1-cx, y1-cy)
	return cx, cy, r, r > 1e-9
}
