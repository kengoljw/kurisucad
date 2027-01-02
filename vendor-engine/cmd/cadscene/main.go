// cadscene 是 kurisucad 的侧车命令：把 go-cad 解析出的场景导出为 NDJSON，
// 供 Rust 主进程流式消费。协议见 DEV-DESIGN §5.4。
//
// 命令：
//
//	kurisuengine.exe version --json         输出引擎版本与能力
//	kurisuengine.exe scene <input> --out <scene.ndjson>
//	kurisuengine.exe render <input> --out <file.png|svg|pdf> [--width 2048] [--sheets]
//	    [--layout NAME] [--window x1,y1,x2,y2] [--paper WxH(mm)] [--scale 1:N]
//
// 通用规则：stdout 只放数据；错误走 stderr 一行 JSON；退出码契约见下。
package main

import (
	"bufio"
	"bytes"
	"encoding/json"
	"fmt"
	"math"
	"os"
	"path/filepath"
	"sort"
	"strconv"
	"strings"

	"github.com/unitedrhino/go-cad"
	"github.com/unitedrhino/go-cad/internal/drawing"
	"github.com/unitedrhino/go-cad/internal/entity"
)

const (
	engineName = "go-cad"
	commit     = "37ad047"
	schema     = 1
)

// 退出码契约（与 kurisucad-engine 对齐）。
const (
	exitOk          = 0
	exitBadArgs     = 2
	exitUnsupported = 3
	exitParseFailed = 4
	exitEmpty       = 5
	exitWriteFailed = 6
)

// stderr 一行 JSON：{"code":..., "message":..., "detail":...}
type errLine struct {
	Code    string `json:"code"`
	Message string `json:"message"`
	Detail  string `json:"detail"`
}

func fail(code int, message, detail string) {
	b, _ := json.Marshal(errLine{Code: errCodeName(code), Message: message, Detail: detail})
	fmt.Fprintln(os.Stderr, string(b))
	os.Exit(code)
}

func errCodeName(code int) string {
	switch code {
	case exitBadArgs:
		return "bad_args"
	case exitUnsupported:
		return "unsupported"
	case exitParseFailed:
		return "parse_failed"
	case exitEmpty:
		return "empty"
	case exitWriteFailed:
		return "write_failed"
	default:
		return "internal"
	}
}

// layoutInfo 图纸空间布局（LAYOUT 对象或 *Paper_Space 兜底）。
type layoutInfo struct {
	name  string
	order int
	block uint64
	ents  []any
}

// isPaperSpaceViewport 判定视口是否为布局自身的「活动视口」：它的
// ViewCtr 与 Center 同为图纸空间坐标（相等），ViewSize 等于自身 Height
// （即 1:1 缩放），表示的是图纸空间本身而非模型空间视图。AutoCAD 不为
// 它绘制模型视口边框；若当作普通视口渲染，会画出一个覆盖整张图纸的
// 巨大边框，并把模型内容整体错投进去。真实模型视口的 ViewCtr 位于模型
// 空间（量级与 Center 相差甚远），ViewSize 也远大于 Height。
func isPaperSpaceViewport(vp *entity.EntViewport) bool {
	if vp.Height <= 0 || vp.ViewSize <= 0 {
		return false
	}
	scale := vp.ViewSize / vp.Height
	if scale < 0.999 || scale > 1.001 {
		return false
	}
	tol := 1e-3 * math.Max(1.0, math.Max(math.Abs(vp.Height), math.Abs(vp.Width)))
	return math.Abs(vp.ViewCtr.X-vp.Center.X) <= tol &&
		math.Abs(vp.ViewCtr.Y-vp.Center.Y) <= tol
}

// filterLayoutEnts 剔除布局的「活动视口」（见 isPaperSpaceViewport），
// 其余图纸空间实体原样保留。
func filterLayoutEnts(ents []any) []any {
	out := make([]any, 0, len(ents))
	for _, e := range ents {
		if vp, ok := e.(*entity.EntViewport); ok && isPaperSpaceViewport(vp) {
			continue
		}
		out = append(out, e)
	}
	return out
}

// collectLayouts 收集全部图纸空间布局（含空布局，便于界面始终显示
// 模型/布局页签；内容在布局视图中按视口/图元绘制）。
func collectLayouts(doc *cad.Document) []layoutInfo {
	internalObjs := doc.InternalObjects()
	var layouts []layoutInfo
	seenPaperBlock := map[uint64]bool{}
	// 顶层图纸空间实体（entmode=1, owner=0 → PspaceSpace）句柄集合：某些
	// AutoCAD 布局把图纸空间内容存于顶层（而非块内），此时布局块为空，但
	// LAYOUT 对象的 handle 列表直接引用这些实体，需据此把内容划归布局。
	psHandles := map[uint64]bool{}
	for _, e := range doc.PspaceSpace {
		if ec, ok := e.(entity.EntityCommon); ok {
			if h := ec.Common().Handle; h != 0 {
				psHandles[h] = true
			}
		}
	}
	for _, obj := range internalObjs {
		if obj == nil {
			continue
		}
		lname, ok := obj.Field("layout_name").(string)
		if !ok || strings.EqualFold(strings.TrimSpace(lname), "Model") {
			continue
		}
		var blkHandle uint64
		for _, hh := range obj.Handles {
			if hh == 0 {
				continue
			}
			if bh := internalObjs[hh]; bh != nil && bh.Name == "BLOCK_HEADER" {
				blkHandle = hh
				break
			}
		}
		if blkHandle == 0 || seenPaperBlock[blkHandle] {
			continue
		}
		order := 0
		if v, ok := obj.Field("tab_order").(int64); ok {
			order = int(v)
		}
		seenPaperBlock[blkHandle] = true
		ents := doc.Blocks[blkHandle]
		// 块为空但 LAYOUT 引用了顶层图纸空间实体 → 内容划归该布局
		if len(ents) == 0 && len(psHandles) > 0 {
			for _, hh := range obj.Handles {
				if psHandles[hh] {
					ents = doc.PspaceSpace
					break
				}
			}
		}
		layouts = append(layouts, layoutInfo{
			name: fixText(lname), order: order, block: blkHandle,
			ents: filterLayoutEnts(ents),
		})
	}
	// 兜底：没有 LAYOUT 对象引用的 *Paper_Space 块头（DXF 常见）。
	var fallbackBlocks []uint64
	for h, g := range internalObjs {
		if g == nil || g.Name != "BLOCK_HEADER" {
			continue
		}
		name, _ := g.Field("name").(string)
		up := strings.ToLower(strings.TrimSpace(name))
		if !(strings.HasPrefix(up, "*paper_space") || up == "$paper_space") {
			continue
		}
		if seenPaperBlock[h] {
			continue
		}
		fallbackBlocks = append(fallbackBlocks, h)
	}
	sort.Slice(fallbackBlocks, func(i, j int) bool { return fallbackBlocks[i] < fallbackBlocks[j] })
	for i, h := range fallbackBlocks {
		layouts = append(layouts, layoutInfo{
			name: fmt.Sprintf("布局 %d", i+1), order: 100 + i, block: h,
			ents: filterLayoutEnts(doc.Blocks[h]),
		})
	}
	// pre-R13 的图纸空间实体单独存档在 PspaceSpace（跳过纯结构标记）。
	hasPsContent := false
	for _, e := range doc.PspaceSpace {
		if _, structural := e.(*entity.EntBlockLike); !structural {
			hasPsContent = true
			break
		}
	}
	if hasPsContent {
		// 仅当 LAYOUT 对象对应的块都没有内容时，才把 PspaceSpace 作为
		// 兜底布局追加，避免与已有布局重复。
		hasLayoutContent := false
		for _, l := range layouts {
			for _, e := range l.ents {
				if _, structural := e.(*entity.EntBlockLike); !structural {
					hasLayoutContent = true
					break
				}
			}
			if hasLayoutContent {
				break
			}
		}
		if len(layouts) == 0 || !hasLayoutContent {
			layouts = append(layouts, layoutInfo{name: "图纸空间", order: 1000, ents: filterLayoutEnts(doc.PspaceSpace)})
		}
	}
	sort.Slice(layouts, func(i, j int) bool {
		if layouts[i].order != layouts[j].order {
			return layouts[i].order < layouts[j].order
		}
		return layouts[i].name < layouts[j].name
	})
	return layouts
}

func main() {
	// 顶层 recover：引擎 panic 走专用退出码 70 + stderr 一行 JSON，不静默崩溃。
	defer func() {
		if r := recover(); r != nil {
			b, _ := json.Marshal(errLine{Code: "panic", Message: "引擎内部错误", Detail: fmt.Sprint(r)})
			fmt.Fprintln(os.Stderr, string(b))
			os.Exit(70)
		}
	}()
	if len(os.Args) < 2 {
		fail(exitBadArgs, "缺少子命令", "支持 version / scene / render")
	}
	switch os.Args[1] {
	case "version":
		cmdVersion(os.Args[2:])
	case "scene":
		cmdScene(os.Args[2:])
	case "render":
		cmdRender(os.Args[2:])
	case "diag":
		cmdDiag(os.Args[2:])
	default:
		fail(exitBadArgs, "未知子命令", os.Args[1])
	}
}

func cmdVersion(args []string) {
	jsonOut := false
	for _, a := range args {
		if a == "--json" {
			jsonOut = true
		}
	}

	if jsonOut {
		v := map[string]any{
			"engine":   engineName,
			"commit":   commit,
			"schema":   schema,
			"versions": supportedVersions(),
		}
		b, _ := json.Marshal(v)
		fmt.Println(string(b))
		return
	}
	fmt.Printf("%s %s (schema %d)\n", engineName, commit, schema)
}


func cmdDiag(args []string) {
	jsonOut := false
	for _, a := range args {
		if a == "--json" {
			jsonOut = true
		}
	}

	if jsonOut {
		v := map[string]any{
			"engine":   engineName,
			"commit":   commit,
			"schema":   schema,
			"versions": supportedVersions(),
			"entities_total": 0,
			"memory_peak_bytes": 0,
			"last_error": "",
		}
		b, _ := json.Marshal(v)
		fmt.Println(string(b))
		return
	}
	fmt.Printf("%s %s (schema %d)
", engineName, commit, schema)
}

func supportedVersions() []string {
	return []string{"AC1004", "AC1006", "AC1009", "AC1012", "AC1014", "AC1015", "AC1018", "AC1021", "AC1024", "AC1027", "AC1032"}
}

func cmdScene(args []string) {
	// 手动解析：选项与位置参数可任意顺序（协议 §5.4）。
	var out string
	var positional []string
	for i := 0; i < len(args); i++ {
		a := args[i]
		switch {
		case a == "--out":
			if i+1 >= len(args) {
				fail(exitBadArgs, "--out 缺少值", "")
			}
			out = args[i+1]
			i++
		case strings.HasPrefix(a, "--out="):
			out = strings.TrimPrefix(a, "--out=")
		default:
			positional = append(positional, a)
		}
	}
	if len(positional) != 1 {
		fail(exitBadArgs, "用法：scene <input> --out <scene.ndjson>", "")
	}
	input := positional[0]
	if out == "" {
		fail(exitBadArgs, "缺少 --out", "")
	}

	if err := checkHeaderVersion(input); err != nil {
		fail(exitUnsupported, "不支持这个文件类型或版本", err.Error())
	}
	doc, classes, err := parseFile(input)
	if err != nil {
		fail(exitParseFailed, "解析失败", err.Error())
	}

	// 写入临时文件再原子改名，避免半截文件被 Rust 读到。
	tmp := out + ".tmp"
	f, err := os.Create(tmp)
	if err != nil {
		fail(exitWriteFailed, "无法创建输出文件", err.Error())
	}
	defer os.Remove(tmp)

	w := &ndjsonWriter{f: f}
	if err := writeScene(w, doc, classes); err != nil {
		f.Close()
		fail(exitWriteFailed, "写场景失败", err.Error())
	}
	if err := w.flush(); err != nil {
		f.Close()
		fail(exitWriteFailed, "写盘失败", err.Error())
	}
	if err := f.Close(); err != nil {
		fail(exitWriteFailed, "写盘失败", err.Error())
	}
	if err := os.Rename(tmp, out); err != nil {
		fail(exitWriteFailed, "重命名输出文件失败", err.Error())
	}
}

// parseWindowArg 解析窗口坐标 "x1,y1,x2,y2"（世界坐标）。
func parseWindowArg(s string) *drawing.Box2 {
	parts := strings.Split(strings.TrimSpace(s), ",")
	if len(parts) != 4 {
		fail(exitBadArgs, "--window 需要 x1,y1,x2,y2 四个坐标", s)
	}
	var v [4]float64
	for i, p := range parts {
		f, err := strconv.ParseFloat(strings.TrimSpace(p), 64)
		if err != nil || math.IsNaN(f) || math.IsInf(f, 0) {
			fail(exitBadArgs, "--window 坐标无效", s)
		}
		v[i] = f
	}
	if !(v[2] > v[0] && v[3] > v[1]) {
		fail(exitBadArgs, "--window 最大值必须大于最小值", s)
	}
	return &drawing.Box2{MinX: v[0], MinY: v[1], MaxX: v[2], MaxY: v[3]}
}

// parsePaperArg 解析纸张尺寸 "宽x高"（毫米，支持 x/X/* 分隔）。
func parsePaperArg(s string) (float64, float64) {
	raw := strings.TrimSpace(s)
	raw = strings.ReplaceAll(raw, "×", "x")
	raw = strings.ReplaceAll(raw, "X", "x")
	raw = strings.ReplaceAll(raw, "*", "x")
	parts := strings.Split(raw, "x")
	if len(parts) != 2 {
		fail(exitBadArgs, "--paper 需要 宽x高（毫米）", s)
	}
	w, err1 := strconv.ParseFloat(strings.TrimSpace(parts[0]), 64)
	h, err2 := strconv.ParseFloat(strings.TrimSpace(parts[1]), 64)
	if err1 != nil || err2 != nil || !(w > 0 && h > 0) || math.IsNaN(w) || math.IsNaN(h) {
		fail(exitBadArgs, "--paper 尺寸无效", s)
	}
	return w, h
}

// parseScaleArg 解析比例尺分母：支持 "100" 或 "1:100"；0/auto 表示自动适配。
func parseScaleArg(s string) float64 {
	raw := strings.TrimSpace(strings.ToLower(s))
	if raw == "" || raw == "auto" || raw == "0" {
		return 0
	}
	if i := strings.LastIndex(raw, ":"); i >= 0 {
		raw = strings.TrimSpace(raw[i+1:])
	}
	v, err := strconv.ParseFloat(raw, 64)
	if err != nil || v < 0 || math.IsNaN(v) || math.IsInf(v, 0) {
		fail(exitBadArgs, "--scale 需要 1:N 形式或分母数值", s)
	}
	return v
}

func cmdRender(args []string) {
	// 手动解析：选项与位置参数可任意顺序。
	var out string
	width := 0
	sheets := false
	layoutName := ""
	var windowBox *drawing.Box2
	var paperW, paperH, scaleDenom float64
	var positional []string
	for i := 0; i < len(args); i++ {
		a := args[i]
		switch {
		case a == "--out":
			if i+1 >= len(args) {
				fail(exitBadArgs, "--out 缺少值", "")
			}
			out = args[i+1]
			i++
		case strings.HasPrefix(a, "--out="):
			out = strings.TrimPrefix(a, "--out=")
		case a == "--width":
			if i+1 >= len(args) {
				fail(exitBadArgs, "--width 缺少值", "")
			}
			w, err := strconv.Atoi(args[i+1])
			if err != nil || w < 1 || w > 16384 {
				fail(exitBadArgs, "--width 需为 1..16384 的整数", args[i+1])
			}
			width = w
			i++
		case a == "--layout":
			if i+1 >= len(args) {
				fail(exitBadArgs, "--layout 缺少值", "")
			}
			layoutName = args[i+1]
			i++
		case strings.HasPrefix(a, "--layout="):
			layoutName = strings.TrimPrefix(a, "--layout=")
		case a == "--window":
			if i+1 >= len(args) {
				fail(exitBadArgs, "--window 缺少值", "")
			}
			windowBox = parseWindowArg(args[i+1])
			i++
		case strings.HasPrefix(a, "--window="):
			windowBox = parseWindowArg(strings.TrimPrefix(a, "--window="))
		case a == "--paper":
			if i+1 >= len(args) {
				fail(exitBadArgs, "--paper 缺少值", "")
			}
			paperW, paperH = parsePaperArg(args[i+1])
			i++
		case strings.HasPrefix(a, "--paper="):
			paperW, paperH = parsePaperArg(strings.TrimPrefix(a, "--paper="))
		case a == "--scale":
			if i+1 >= len(args) {
				fail(exitBadArgs, "--scale 缺少值", "")
			}
			scaleDenom = parseScaleArg(args[i+1])
			i++
		case strings.HasPrefix(a, "--scale="):
			scaleDenom = parseScaleArg(strings.TrimPrefix(a, "--scale="))
		case a == "--sheets":
			sheets = true
		default:
			positional = append(positional, a)
		}
	}
	if len(positional) != 1 {
		fail(exitBadArgs, "用法：render <input> --out <file.png|svg|pdf>", "")
	}
	input := positional[0]
	if out == "" {
		fail(exitBadArgs, "缺少 --out", "")
	}

	if err := checkHeaderVersion(input); err != nil {
		fail(exitUnsupported, "不支持这个文件类型或版本", err.Error())
	}
	doc, _, err := parseFile(input)
	if err != nil {
		fail(exitParseFailed, "解析失败", err.Error())
	}

	renderDoc := doc
	if layoutName != "" {
		var target *layoutInfo
		layouts := collectLayouts(doc)
		for i := range layouts {
			if strings.EqualFold(strings.TrimSpace(layouts[i].name), strings.TrimSpace(layoutName)) {
				target = &layouts[i]
				break
			}
		}
		if target == nil {
			fail(exitBadArgs, "找不到指定布局", layoutName)
		}
		renderDoc = buildLayoutDoc(doc, *target)
	}

	opts := cad.RenderOptions{
		Width:         width,
		Window:        windowBox,
		PaperWidthMM:  paperW,
		PaperHeightMM: paperH,
		ScaleDenom:    scaleDenom,
		PaperSpace:    layoutName != "",
	}
	ext := strings.ToLower(filepath.Ext(out))
	switch {
	case ext == ".svg":
		if sheets {
			if err := writeSheets(out, func() ([]cad.SheetResult, error) {
				return cad.RenderAllSheets(renderDoc, opts, "svg")
			}); err != nil {
				fail(exitWriteFailed, "写 SVG 失败", err.Error())
			}
			return
		}
		data, err := cad.RenderSVG(renderDoc, opts)
		if err != nil {
			fail(exitParseFailed, "渲染 SVG 失败", err.Error())
		}
		if err := os.WriteFile(out, data, 0644); err != nil {
			fail(exitWriteFailed, "写 SVG 失败", err.Error())
		}
	case ext == ".pdf":
		if sheets {
			data, err := cad.RenderSheetsPDF(renderDoc, opts)
			if err != nil {
				fail(exitParseFailed, "渲染 PDF 失败", err.Error())
			}
			if err := os.WriteFile(out, data, 0644); err != nil {
				fail(exitWriteFailed, "写 PDF 失败", err.Error())
			}
			return
		}
		data, err := cad.RenderPDF(renderDoc, opts)
		if err != nil {
			fail(exitParseFailed, "渲染 PDF 失败", err.Error())
		}
		if err := os.WriteFile(out, data, 0644); err != nil {
			fail(exitWriteFailed, "写 PDF 失败", err.Error())
		}
	default: // png
		if sheets {
			if err := writeSheets(out, func() ([]cad.SheetResult, error) {
				return cad.RenderAllSheets(renderDoc, opts, "png")
			}); err != nil {
				fail(exitWriteFailed, "写 PNG 失败", err.Error())
			}
			return
		}
		data, err := cad.RenderPNG(renderDoc, opts)
		if err != nil {
			fail(exitParseFailed, "渲染 PNG 失败", err.Error())
		}
		if err := os.WriteFile(out, data, 0644); err != nil {
			fail(exitWriteFailed, "写 PNG 失败", err.Error())
		}
	}
}

// buildLayoutDoc 构造只含指定布局图纸空间内容（含视口内模型空间投影）
// 的临时文档，复用现有 PNG/SVG/PDF 渲染管线。
func buildLayoutDoc(doc *cad.Document, li layoutInfo) *cad.Document {
	ld := *doc
	ld.PspaceSpace = nil
	ld.ExtraPrimitives = nil
	var ents []any
	var viewports []*entity.EntViewport
	for _, ent := range li.ents {
		if _, ok := ent.(*entity.EntBlockLike); ok {
			continue
		}
		if vp, ok := ent.(*entity.EntViewport); ok {
			if vp.Width > 0 && vp.Height > 0 && !isPaperSpaceViewport(vp) {
				viewports = append(viewports, vp)
			}
			continue
		}
		ents = append(ents, ent)
	}
	ld.ModelSpace = ents
	if len(viewports) > 0 {
		ld.ExtraPrimitives = viewportPrimitives(doc, viewports)
	}
	return &ld
}

// viewportPrimitives 把模型空间图元按各视口的视图中心/视图高度变换到
// 图纸空间并裁剪到视口矩形内，供布局导出显示模型内容。
func viewportPrimitives(doc *cad.Document, vps []*entity.EntViewport) []drawing.Primitive {
	modelDoc := *doc
	modelDoc.PspaceSpace = nil
	modelDoc.ExtraPrimitives = nil
	ts := drawing.NewTessellator(&modelDoc)
	ts.Budget = 2000000
	models := ts.ExpandAll()
	if len(models) == 0 {
		return nil
	}
	var out []drawing.Primitive
	for _, vp := range vps {
		scale := vp.Height / vp.ViewSize
		if vp.ViewSize <= 0 || !(scale > 0) || math.IsInf(scale, 0) || math.IsNaN(scale) {
			continue
		}
		ct, st := math.Cos(vp.ViewTwist), math.Sin(vp.ViewTwist)
		minX, maxX := vp.Center.X-vp.Width/2, vp.Center.X+vp.Width/2
		minY, maxY := vp.Center.Y-vp.Height/2, vp.Center.Y+vp.Height/2
		paperX := func(x, y float64) float64 {
			dx, dy := (x-vp.ViewCtr.X)*scale, (y-vp.ViewCtr.Y)*scale
			return vp.Center.X + dx*ct - dy*st
		}
		paperY := func(x, y float64) float64 {
			dx, dy := (x-vp.ViewCtr.X)*scale, (y-vp.ViewCtr.Y)*scale
			return vp.Center.Y + dx*st + dy*ct
		}
		// 视口边框（非打印图层不画）
		if lc, ok := doc.LayerColors[vp.Layer]; ok && !lc.NoPlot {
			out = append(out, drawing.Primitive{
				Kind: 0, Color: vp.Color, Layer: vp.Layer, Kind0: "VIEWPORT",
				Strokes: []drawing.Stroke{
					{minX, minY, maxX, minY}, {maxX, minY, maxX, maxY},
					{maxX, maxY, minX, maxY}, {minX, maxY, minX, minY},
				},
			})
		}
		for _, p := range models {
			switch p.Kind {
			case 0:
				var strokes []drawing.Stroke
				for _, s := range p.Strokes {
					x1, y1 := paperX(s.X1, s.Y1), paperY(s.X1, s.Y1)
					x2, y2 := paperX(s.X2, s.Y2), paperY(s.X2, s.Y2)
					if cx1, cy1, cx2, cy2, ok := clipSegmentRect(x1, y1, x2, y2, minX, minY, maxX, maxY); ok {
						strokes = append(strokes, drawing.Stroke{X1: cx1, Y1: cy1, X2: cx2, Y2: cy2})
					}
				}
				if len(strokes) > 0 {
					out = append(out, drawing.Primitive{
						Kind: 0, Strokes: strokes, Color: p.Color, Layer: p.Layer, Kind0: p.Kind0,
					})
				}
			case 1:
				lb := p.Lb
				x, y := paperX(lb.X, lb.Y), paperY(lb.X, lb.Y)
				if x < minX || x > maxX || y < minY || y > maxY {
					continue
				}
				lb.X, lb.Y = x, y
				lb.Rot += vp.ViewTwist
				lb.W *= scale
				lb.H *= scale
				if lb.Tx != nil {
					tx := *lb.Tx
					rot := func(ux, uy float64) (float64, float64) {
						return (ux*ct - uy*st) * scale, (ux*st + uy*ct) * scale
					}
					tx.Ux, tx.Uy = rot(tx.Ux, tx.Uy)
					tx.Vx, tx.Vy = rot(tx.Vx, tx.Vy)
					tx.HWorld *= scale
					tx.RectWidth *= scale
					lb.Tx = &tx
				}
				out = append(out, drawing.Primitive{
					Kind: 1, Lb: lb, Color: p.Color, Layer: p.Layer, Kind0: p.Kind0,
				})
			}
		}
	}
	return out
}

// clipSegmentRect Liang-Barsky 线段裁剪到矩形。
func clipSegmentRect(x1, y1, x2, y2, minX, minY, maxX, maxY float64) (float64, float64, float64, float64, bool) {
	dx, dy := x2-x1, y2-y1
	t0, t1 := 0.0, 1.0
	clip := func(p, q float64) bool {
		if p == 0 {
			return q >= 0
		}
		r := q / p
		if p < 0 {
			if r > t1 {
				return false
			}
			if r > t0 {
				t0 = r
			}
		} else {
			if r < t0 {
				return false
			}
			if r < t1 {
				t1 = r
			}
		}
		return true
	}
	if !clip(-dx, x1-minX) || !clip(dx, maxX-x1) || !clip(-dy, y1-minY) || !clip(dy, maxY-y1) {
		return 0, 0, 0, 0, false
	}
	return x1 + t0*dx, y1 + t0*dy, x1 + t1*dx, y1 + t1*dy, true
}

// writeSheets 把多图幅结果写为 <输出名>-<序号>-<图名>.<ext> 多文件。
func writeSheets(out string, render func() ([]cad.SheetResult, error)) error {
	results, err := render()
	if err != nil {
		return err
	}
	ext := filepath.Ext(out)
	base := strings.TrimSuffix(out, ext)
	seen := map[string]int{}
	for i, r := range results {
		name := cad.SanitizeSheetName(r.Name)
		// 同批导出重名图框去重：第二次起按 -2、-3 递增
		seen[name]++
		if n := seen[name]; n > 1 {
			name = fmt.Sprintf("%s-%d", name, n)
		}
		p := fmt.Sprintf("%s-%d-%s%s", base, i+1, name, ext)
		if err := os.WriteFile(p, r.Data, 0644); err != nil {
			return err
		}
	}
	return nil
}

// supportedMagics 是 go-cad 引擎能解码的 DWG 版本魔数。
// 注意：AutoCAD 2018 引入 AC1032 后，2019–2027+ 的存盘仍沿用 AC1032，
// 因此 AC1032 实际覆盖 2018 年及以后的所有 AutoCAD 版本。
var supportedMagics = map[string]bool{
	"AC1004": true, "AC1006": true, "AC1009": true, "AC1012": true,
	"AC1014": true, "AC1015": true, "AC1018": true, "AC1021": true,
	"AC1024": true, "AC1027": true, "AC1032": true,
}

// checkHeaderVersion 提前检查文件头版本：已知范围之外（例如未来新格式
// AC1033+）直接返回明确的不支持原因，避免被当成「加密或损坏」。
func checkHeaderVersion(path string) error {
	f, err := os.Open(path)
	if err != nil {
		return nil // 读取失败交给解析阶段报错
	}
	defer f.Close()
	buf := make([]byte, 65536)
	n, _ := f.Read(buf)
	buf = buf[:n]
	if len(buf) == 0 {
		return nil
	}
	ext := strings.ToLower(filepath.Ext(path))
	check := func(ver string) error {
		ver = strings.TrimSpace(ver)
		if len(ver) < 6 || !strings.HasPrefix(ver, "AC10") {
			return nil
		}
		ver = ver[:6]
		if supportedMagics[ver] {
			return nil
		}
		return fmt.Errorf("DWG/DXF 版本 %s 高于当前支持的最高格式 AC1032（AutoCAD 2018 起沿用同一格式，覆盖 2018–2027+）；请另存为 AutoCAD 2018 或更低版本", ver)
	}
	if ext == ".dxf" || ext == ".dxfb" {
		if idx := bytes.Index(buf, []byte("$ACADVER")); idx >= 0 {
			rest := buf[idx+len("$ACADVER"):]
			lines := bytes.SplitN(rest, []byte("\n"), 4)
			for _, ln := range lines[1:] {
				if v := strings.TrimSpace(string(ln)); len(v) >= 6 && strings.HasPrefix(v, "AC10") {
					return check(v)
				}
			}
		}
		return nil
	}
	if len(buf) >= 6 && strings.HasPrefix(string(buf[:4]), "AC10") {
		return check(string(buf[:6]))
	}
	return nil
}

// parseFile 按扩展名分派解析器，并尽量取回 CLASSES 段类名表（类码 → 类名）。
func parseFile(path string) (*cad.Document, map[uint16]string, error) {
	data, err := os.ReadFile(path)
	if err != nil {
		return nil, nil, err
	}
	ext := strings.ToLower(filepath.Ext(path))
	var doc *cad.Document
	if ext == ".dxf" || ext == ".dxfb" {
		doc, err = cad.ParseDXF(data)
	} else {
		doc, err = cad.Parse(data)
	}
	if err != nil {
		return nil, nil, err
	}
	classes := map[uint16]string{}
	if ext != ".dxf" && ext != ".dxfb" {
		if m, e := doc.LoadDynamicTypes(data); e == nil {
			classes = m
		} else if m, e := doc.LoadR2000Classes(data); e == nil {
			classes = m
		}
	}
	return doc, classes, nil
}

// ndjsonWriter 逐行写 JSON 对象。
// 行级 Write 走 1 MiB 缓冲：十万实体场景原本每行一次 write(2)，这里合并成
// 约每 1 MiB 一次；输出字节与逐行直写完全一致（换行仍由 line 追加）。
type ndjsonWriter struct {
	f  *os.File
	bw *bufio.Writer
}

func (w *ndjsonWriter) line(v any) error {
	b, err := json.Marshal(v)
	if err != nil {
		return err
	}
	b = append(b, '\n')
	if w.bw == nil {
		w.bw = bufio.NewWriterSize(w.f, 1<<20)
	}
	_, err = w.bw.Write(b)
	return err
}

// flush 把缓冲行刷到文件；调用方必须在 f.Close() 之前调用并把错误按原样上报。
func (w *ndjsonWriter) flush() error {
	if w.bw == nil {
		return nil
	}
	return w.bw.Flush()
}

// writeScene 遍历文档写 scene.ndjson。顺序固定：meta → layer* → blockdef* →
// entity* → sheet* → stats → end。
func writeScene(w *ndjsonWriter, doc *cad.Document, classes map[uint16]string) error {
	extmin, extmax := extents(doc)

	if err := w.line(map[string]any{
		"type":     "meta",
		"schema":   schema,
		"dwg":      doc.Version(),
		"units":    "unit", // go-cad 当前不解析 INSUNITS，主进程按图纸单位兜底
		"insunits": 0,
		"extmin":   []float64{extmin[0], extmin[1]},
		"extmax":   []float64{extmax[0], extmax[1]},
	}); err != nil {
		return err
	}

	// 图层：handle → LayerColor。同时建立 handle → 数组下标映射，
	// 供实体行的 layer 字段（协议用索引，见 DEV-DESIGN §5.5 Entity.layer: u16）。
	layerIndex := make(map[uint64]int, len(doc.LayerColors))
	handles := make([]uint64, 0, len(doc.LayerColors))
	for h := range doc.LayerColors {
		handles = append(handles, h)
	}
	sort.Slice(handles, func(i, j int) bool { return handles[i] < handles[j] })

	i := 0
	internalObjs := doc.InternalObjects()
	ltypeName := func(h uint64) string {
		g := internalObjs[h]
		if g == nil || g.Name != "LTYPE" {
			return ""
		}
		if s, ok := g.Field("name").(string); ok {
			return fixText(s)
		}
		return ""
	}
	for _, handle := range handles {
		lc := doc.LayerColors[handle]
		r, g, b := layerRGB(lc)
		lt := lc.Linetype
		if lt == "" && lc.LtypeHandle != 0 {
			lt = ltypeName(lc.LtypeHandle)
		}
		if lt == "" {
			lt = "CONTINUOUS"
		}
		lw := int(lc.Lineweight)
		if lw <= 0 {
			lw = -3
		}
		if err := w.line(map[string]any{
			"type":       "layer",
			"name":       fixText(lc.Name),
			"color":      []int{r, g, b},
			"linetype":   lt,
			"lineweight": lw,
			"frozen":     lc.Frozen,
			"off":        lc.Off,
			"locked":     lc.Locked,
			"plot":       !lc.NoPlot,
			"handle":     fmt.Sprintf("%X", handle),
		}); err != nil {
			return err
		}
		layerIndex[handle] = i
		i++
	}

	// 块定义：块内几何以局部坐标输出，由 Rust 侧做 INSERT 展开。
	v2, v3 := vertexIndex(doc)
	var proxyCount, proxyRendered, tchCount int64
	layerOf := func(ent any, layerIndex map[uint64]int) int {
		if c, ok := ent.(entity.EntityCommon); ok {
			if idx, ok := layerIndex[c.Common().Layer]; ok {
				return idx
			}
		}
		return 0
	}
	emitProxy := func(p *entity.EntProxyEntity, layer int) []map[string]any {
		rows, chunks := proxyRows(p, layer, fmt.Sprintf("%X", p.Handle))
		proxyCount++
		if chunks > 0 {
			proxyRendered++
		}
		return rows
	}
	// 把一组实体转成协议行（布局实体与块定义复用）；跳过 BLOCK/ENDBLK 结构标记。
	serializeList := func(list []any) []map[string]any {
		rows := make([]map[string]any, 0)
		for _, ent := range list {
			if _, structural := ent.(*entity.EntBlockLike); structural {
				continue
			}
			if p, ok := ent.(*entity.EntProxyEntity); ok {
				rows = append(rows, emitProxy(p, layerOf(ent, layerIndex))...)
				continue
			}
			if ml, ok := ent.(*entity.EntMLeader); ok {
				rows = append(rows, mleaderRows(ml, layerOf(ent, layerIndex), fmt.Sprintf("%X", ml.Handle), doc)...)
				continue
			}
			if row := entityLine(ent, layerIndex, v2, v3, doc); row != nil {
				rows = append(rows, row)
			}
		}
		return rows
	}
	blockHandles := make([]uint64, 0, len(doc.Blocks))
	for handle := range doc.Blocks {
		blockHandles = append(blockHandles, handle)
	}
	sort.Slice(blockHandles, func(a, b int) bool { return blockHandles[a] < blockHandles[b] })
	for _, handle := range blockHandles {
		rows := make([]map[string]any, 0, len(doc.Blocks[handle]))
		for _, inner := range doc.Blocks[handle] {
			if p, ok := inner.(*entity.EntProxyEntity); ok {
				for _, pr := range emitProxy(p, layerOf(inner, layerIndex)) {
					delete(pr, "type")
					rows = append(rows, pr)
				}
				continue
			}
			if row := entityLine(inner, layerIndex, v2, v3, doc); row != nil {
				delete(row, "type")
				rows = append(rows, row)
			}
		}
		if err := w.line(map[string]any{
			"type":     "blockdef",
			"name":     fmt.Sprintf("block_%X", handle),
			"handle":   fmt.Sprintf("%X", handle),
			"entities": rows,
		}); err != nil {
			return err
		}
	}

	// 实体：逐个序列化。成功产出数据行的计 by_kind，否则计 skipped。
	// BLOCK/ENDBLK 是块结构标记（不是可绘实体）：从实体总数里排除，
	// 保证 serialized + skipped == entities。
	stats := map[string]int64{}
	var serialized, skippedTotal, modelEntityCount int64
	for _, ent := range doc.ModelSpace {
		if _, structural := ent.(*entity.EntBlockLike); !structural {
			modelEntityCount++
		}
	}
	for _, ent := range doc.ModelSpace {
		if isTchEntity(ent) {
			tchCount++
		}
		if _, structural := ent.(*entity.EntBlockLike); structural {
			continue
		}
		if ml, ok := ent.(*entity.EntMLeader); ok {
			rows := mleaderRows(ml, layerOf(ent, layerIndex), fmt.Sprintf("%X", ml.Handle), doc)
			if len(rows) == 0 {
				stats["skipped_"+entityKindName(ent)]++
				skippedTotal++
				continue
			}
			stats["mleader"]++
			for _, row := range rows {
				if err := w.line(row); err != nil {
					return err
				}
			}
			serialized++
			continue
		}
		if p, ok := ent.(*entity.EntProxyEntity); ok {
			rows := emitProxy(p, layerOf(ent, layerIndex))
			if len(rows) == 0 {
				stats["proxy_empty"]++
				stats["skipped_proxy"]++
				skippedTotal++
				continue
			}
			stats["proxy"] += int64(len(rows))
			for _, row := range rows {
				if err := w.line(row); err != nil {
					return err
				}
			}
			serialized++
			continue
		}
		kind := entityKindName(ent)
		row := entityLine(ent, layerIndex, v2, v3, doc)
		if row == nil {
			// 未实现序列化的实体类型：记为 skipped，不产出数据行。
			stats["skipped_"+kind]++
			skippedTotal++
			continue
		}
		stats[kind]++
		if err := w.line(row); err != nil {
			return err
		}
		serialized++
	}
	// 天正/代理对象统计（供主进程提示或诊断）。
	if proxyCount > 0 {
		stats["proxy_entities"] = proxyCount
	}
	if proxyRendered > 0 {
		stats["proxy_rendered"] = proxyRendered
	}
	if tchCount > 0 {
		stats["tch_entities"] = tchCount
	}
	// CLASSES 段中的天正类名清单（TCH/TDb/TArch/AEC_ 前缀）。
	tchClasses := make([]string, 0)
	for _, name := range classes {
		up := strings.ToUpper(strings.TrimSpace(name))
		if strings.HasPrefix(up, "TCH") || strings.HasPrefix(up, "TDB") || strings.HasPrefix(up, "TARCH") || strings.HasPrefix(up, "AEC_") || strings.HasPrefix(up, "GCAD") || strings.HasPrefix(up, "GSTAR") {
			tchClasses = append(tchClasses, fixText(name))
		}
	}
	sort.Strings(tchClasses)

	// 图纸空间布局：LAYOUT 对象（名称/页签序 + 指向的图纸空间块）优先，
	// 无 LAYOUT 对象时（如 DXF）按 *Paper_Space 块头兜底。
	for _, l := range collectLayouts(doc) {
		rows := serializeList(l.ents)
		if err := w.line(map[string]any{
			"type": "layout", "name": l.name, "tab_order": l.order, "entities": rows,
		}); err != nil {
			return err
		}
	}

	// 图框：go-cad DetectSheets 兜底返回「整图」单张。
	for _, s := range cad.DetectSheets(doc) {
		if err := w.line(map[string]any{
			"type": "sheet",
			"no":   s.Name,
			"name": s.Name,
			"bbox": []float64{s.Box[0], s.Box[1], s.Box[2], s.Box[3]},
		}); err != nil {
			return err
		}
	}

	statsRow := map[string]any{
		"type":       "stats",
		"entities":   modelEntityCount,
		"serialized": serialized,
		"skipped":    skippedTotal,
		"texts":      int64(len(doc.Texts())),
		"by_kind":    stats,
		"by_layer":   layerCounts(doc),
	}
	if len(tchClasses) > 0 {
		statsRow["tch_classes"] = tchClasses
	}
	if err := w.line(statsRow); err != nil {
		return err
	}
	return w.line(map[string]any{"type": "end"})
}

// vertexIndex 建立顶点句柄 → 顶点实体的索引（POLYLINE2D/3D 聚合用）。
func vertexIndex(doc *cad.Document) (map[uint64]*entity.EntVertex2d, map[uint64]*entity.EntVertex3d) {
	v2 := map[uint64]*entity.EntVertex2d{}
	v3 := map[uint64]*entity.EntVertex3d{}
	scan := func(list []any) {
		for _, e := range list {
			switch t := e.(type) {
			case *entity.EntVertex2d:
				v2[t.Handle] = t
			case *entity.EntVertex3d:
				v3[t.Handle] = t
			}
		}
	}
	scan(doc.ModelSpace)
	scan(doc.PspaceSpace)
	for _, list := range doc.Blocks {
		scan(list)
	}
	return v2, v3
}

// entityLine 把单个实体序列化为协议行；不支持的实体返回 nil（上层记为 skipped）。
// 在原有行上补上解析后的实体自身颜色 color（BYLAYER/BYBLOCK 或无显式颜色时省略，
// 由主程序回落图层色）。
func entityLine(ent any, layerIndex map[uint64]int, v2 map[uint64]*entity.EntVertex2d, v3 map[uint64]*entity.EntVertex3d, doc *cad.Document) map[string]any {
	row := entityLineRaw(ent, layerIndex, v2, v3, doc)
	if row == nil {
		return nil
	}
	if base, ok := ent.(entity.EntityCommon); ok {
		c := base.Common()
		if rgb, ok := entityRGB(c.Color); ok {
			row["color"] = []int{rgb[0], rgb[1], rgb[2]}
		}
		if lw, ok := entityLineweight(c); ok {
			row["lineweight"] = lw
		}
		if lt := c.LtypeName; lt != "" && !strings.EqualFold(lt, "BYLAYER") && !strings.EqualFold(lt, "BYBLOCK") {
			row["linetype"] = lt
		}
	}
	return row
}

// dwgLineweightTable DWG 内联线宽枚举（0..23 → 1/100 mm）。
var dwgLineweightTable = [...]int16{0, 5, 9, 13, 15, 18, 20, 25, 30, 35, 40, 50, 53, 60, 70, 80, 90, 100, 106, 120, 140, 158, 200, 211}

// entityLineweight 取实体显式线宽（1/100 mm，>0）。
// DXF 路径：BaseEntity.Linewt（370 组码原值）；DWG 路径：公共头 RC 枚举。
// BYLAYER/BYBLOCK/默认/0 不输出，由主程序回落图层线宽。
func entityLineweight(c *entity.BaseEntity) (int16, bool) {
	if c.Linewt > 0 {
		return c.Linewt, true
	}
	if c.Linewt == 0 && c.Head != nil {
		lw := c.Head.Linewt
		if lw > 0 && lw < uint16(len(dwgLineweightTable)) {
			if v := dwgLineweightTable[lw]; v > 0 {
				return v, true
			}
		}
	}
	return 0, false
}

// entityRGB 解析实体颜色：真彩色优先，其次 ACI 索引。
// ACI 256=BYLAYER、0=BYBLOCK，返回 false 交给图层/块回落。
func entityRGB(col entity.EntColor) ([3]int, bool) {
	if col.HasTrue {
		r, g, b := drawing.SplitTrueColor(col.TrueColor & 0x00FFFFFF)
		return [3]int{int(r), int(g), int(b)}, true
	}
	if col.HasIndex {
		idx := col.Index
		if idx == 0 || idx == 256 {
			return [3]int{}, false
		}
		if r, g, b, ok := drawing.AciColor(idx, true); ok {
			return [3]int{int(r), int(g), int(b)}, true
		}
	}
	return [3]int{}, false
}

// textAnchor 求 TEXT/ATTRIB 的对齐锚点（世界坐标）与输出用 halign。
//
// AutoCAD 单行文字的对齐语义（组码 10=Insertion，11=AlignPt）：
//   - halign=0（Left）：锚点即 Insertion，文字自左向右。
//   - halign=1/2/4（Center/Right/Middle）：AlignPt 是水平参考点。
//   - halign=3（Aligned）：文字基线被拉正到两点连线（不拉伸）。
//   - halign=5（Fit）：文字在 Insertion→AlignPt 之间拉伸/居中；短字符实际
//     以跨度中心为锚居中显示（如立面索引符号里的数字“2”“-”居半圆中央）。
//
// 返回 (x, y, halign)。halign 恒为 0/1/2，供渲染侧按三点锚定。
func textAnchor(ix, iy float64, ap *entity.Point2, hAlign, vAlign uint16) (float64, float64, uint16) {
	switch hAlign {
	case 5: // Fit：跨度中心居中（短字符不拉伸，避免把“-”拉成长线）
		if ap != nil {
			return (ix + ap.X) / 2, iy, 1 // Center
		}
		return ix, iy, 0 // 无第二点，回退左对齐
	case 3: // Aligned：同 Fit 的水平居中但基线沿两点连线
		if ap != nil {
			return (ix + ap.X) / 2, iy, 1
		}
		return ix, iy, 0
	case 4: // Middle：水平居中
		if ap != nil {
			return ap.X, iy, 1
		}
		return ix, iy, 0
	case 1: // Center
		if ap != nil {
			return ap.X, ap.Y, 1
		}
		return ix, iy, 1
	case 2: // Right
		if ap != nil {
			return ap.X, ap.Y, 2
		}
		return ix, iy, 2
	default: // 0=Left；无对齐点
		if (hAlign != 0 || vAlign != 0) && ap != nil {
			return ap.X, ap.Y, 0
		}
		return ix, iy, 0
	}
}

func entityLineRaw(ent any, layerIndex map[uint64]int, v2 map[uint64]*entity.EntVertex2d, v3 map[uint64]*entity.EntVertex3d, doc *cad.Document) map[string]any {
	base, ok := ent.(entity.EntityCommon)
	if !ok {
		return nil
	}
	c := base.Common()
	layer := 0
	if idx, ok := layerIndex[c.Layer]; ok {
		layer = idx
	}

	switch e := ent.(type) {
	case *entity.EntLine:
		return map[string]any{
			"type": "entity", "kind": "line", "layer": layer, "handle": fmt.Sprintf("%X", c.Handle),
			"p1": []float64{e.Start.X, e.Start.Y}, "p2": []float64{e.End.X, e.End.Y},
		}
	case *entity.EntCircle:
		return map[string]any{
			"type": "entity", "kind": "circle", "layer": layer, "handle": fmt.Sprintf("%X", c.Handle),
			"center": []float64{e.Center.X, e.Center.Y}, "r": e.Radius,
		}
	case *entity.EntArc:
		return map[string]any{
			"type": "entity", "kind": "arc", "layer": layer, "handle": fmt.Sprintf("%X", c.Handle),
			"center": []float64{e.Center.X, e.Center.Y}, "r": e.Radius,
			"a0": e.AngleStart, "a1": e.AngleEnd,
		}
	case *entity.EntPoint:
		return map[string]any{
			"type": "entity", "kind": "point", "layer": layer, "handle": fmt.Sprintf("%X", c.Handle),
			"at": []float64{e.Location.X, e.Location.Y},
		}
	case *entity.EntEllipse:
		return map[string]any{
			"type": "entity", "kind": "ellipse", "layer": layer, "handle": fmt.Sprintf("%X", c.Handle),
			"center": []float64{e.Center.X, e.Center.Y},
			"major":  []float64{e.MajorAxis.X, e.MajorAxis.Y}, "ratio": e.Ratio,
			"a0": e.StartAng, "a1": e.EndAng,
		}
	case *entity.EntLwPolyline:
		pts := make([][]float64, 0, len(e.Vertices))
		for _, v := range e.Vertices {
			pts = append(pts, []float64{v.X, v.Y})
		}
		return map[string]any{
			"type": "entity", "kind": "polyline", "layer": layer, "handle": fmt.Sprintf("%X", c.Handle),
			"closed": e.Closed, "pts": pts, "bulges": e.Bulges,
		}
	case *entity.EntText:
		x, y, halign := textAnchor(e.Insertion.X, e.Insertion.Y, e.AlignPt, e.HAlign, e.VAlign)
		return map[string]any{
			"type": "entity", "kind": "text", "layer": layer, "handle": fmt.Sprintf("%X", c.Handle),
			"text": fixText(drawing.StripMTextFormat(e.Text)), "at": []float64{x, y},
			"h": e.Height, "rot": e.Rotation, "halign": halign, "valign": e.VAlign, "style": "",
		}
	case *entity.EntMText:
		return map[string]any{
			"type": "entity", "kind": "mtext", "layer": layer, "handle": fmt.Sprintf("%X", c.Handle),
			"text": fixText(drawing.StripMTextFormat(e.Text)),
			"at":   []float64{e.Insertion.X, e.Insertion.Y},
			"h":    e.TextHeight, "rot": math.Atan2(e.XAxisDir.Y, e.XAxisDir.X), "style": "",
			"attach": e.Attachment,
		}
	case *entity.EntSpline:
		pts := make([][]float64, 0, len(e.ControlPoints)+len(e.FitPoints))
		if len(e.ControlPoints) > 0 {
			for _, p := range e.ControlPoints {
				pts = append(pts, []float64{p.X, p.Y})
			}
		} else {
			for _, p := range e.FitPoints {
				pts = append(pts, []float64{p.X, p.Y})
			}
		}
		return map[string]any{
			"type": "entity", "kind": "spline", "layer": layer, "handle": fmt.Sprintf("%X", c.Handle),
			"closed": e.Closed, "degree": e.Degree, "pts": pts,
		}
	case *entity.EntInsert:
		attribs := make([]map[string]any, 0, len(e.Attribs))
		for _, ah := range e.Attribs {
			if a, ok := doc.Attribs[ah]; ok {
				if row := entityLine(a, layerIndex, v2, v3, doc); row != nil {
					delete(row, "type")
					attribs = append(attribs, row)
				}
			}
		}
		row := map[string]any{
			"type": "entity", "kind": "insert", "layer": layer, "handle": fmt.Sprintf("%X", c.Handle),
			"block": fmt.Sprintf("%X", e.BlockHeader),
			"at":    []float64{e.Position.X, e.Position.Y},
			"scale": []float64{e.Scale.X, e.Scale.Y}, "rot": e.Rotation,
			"attribs": attribs,
		}
		if sf := doc.BlockClips[c.Handle]; sf != nil && len(sf.ClipVerts) >= 3 {
			pts := make([][]float64, 0, len(sf.ClipVerts))
			for _, v := range sf.ClipVerts {
				pts = append(pts, []float64{v[0], v[1]})
			}
			row["clip"] = pts
		}
		return row
	case *entity.EntAttrib:
		x, y, halign := textAnchor(e.Insertion.X, e.Insertion.Y, e.AlignPt, e.HAlign, e.VAlign)
		return map[string]any{
			"type": "entity", "kind": "text", "layer": layer, "handle": fmt.Sprintf("%X", c.Handle),
			"text": fixText(drawing.StripMTextFormat(e.Text)), "at": []float64{x, y},
			"h": e.Height, "rot": e.Rotation, "halign": halign, "valign": e.VAlign, "style": "",
		}
	case *entity.EntHatch:
		loops := make([][][]float64, 0, len(e.Paths))
		for _, p := range e.Paths {
			pts := make([][]float64, 0, len(p.Points))
			for _, v := range p.Points {
				pts = append(pts, []float64{v.X, v.Y})
			}
			if len(pts) >= 2 {
				if pts[0][0] != pts[len(pts)-1][0] || pts[0][1] != pts[len(pts)-1][1] {
					pts = append(pts, pts[0])
				}
				loops = append(loops, pts)
			}
		}
		if len(loops) == 0 {
			return nil
		}
		defs := make([]map[string]any, 0, len(e.Deflines))
		for _, dl := range e.Deflines {
			dashes := dl.Dashes
			if dashes == nil {
				dashes = []float64{}
			}
			defs = append(defs, map[string]any{
				"angle":  dl.Angle,
				"pt0":    []float64{dl.Pt0.X, dl.Pt0.Y},
				"offset": []float64{dl.Offset.X, dl.Offset.Y},
				"dashes": dashes,
			})
		}
		return map[string]any{
			"type": "entity", "kind": "hatch", "layer": layer, "handle": fmt.Sprintf("%X", c.Handle),
			"solid": e.SolidFill, "loops": loops,
			"pattern": fixText(e.Name), "angle": e.Angle, "scale": e.ScaleSpacing,
			"double": e.DoubleFlag, "pattern_type": e.PatternType, "deflines": defs,
		}
	case *entity.EntLeader:
		pts := make([][]float64, 0, len(e.Points))
		for _, p := range e.Points {
			pts = append(pts, []float64{p.X, p.Y})
		}
		if len(pts) < 2 {
			return nil
		}
		return map[string]any{
			"type": "entity", "kind": "polyline", "layer": layer, "handle": fmt.Sprintf("%X", c.Handle),
			"closed": false, "pts": pts, "bulges": []float64{},
		}
	case *entity.EntMLine:
		pts := make([][]float64, 0, len(e.Vertices))
		for _, v := range e.Vertices {
			pts = append(pts, []float64{v.Position.X, v.Position.Y})
		}
		if len(pts) < 2 {
			return nil
		}
		return map[string]any{
			"type": "entity", "kind": "polyline", "layer": layer, "handle": fmt.Sprintf("%X", c.Handle),
			"closed": e.OpenClosed == 0, "pts": pts, "bulges": []float64{},
		}
	case *entity.EntDimension:
		if e.AnonymousBlock != 0 && len(doc.Blocks[e.AnonymousBlock]) > 0 {
			return map[string]any{
				"type": "entity", "kind": "insert", "layer": layer, "handle": fmt.Sprintf("%X", c.Handle),
				"block": fmt.Sprintf("%X", e.AnonymousBlock),
				"at":    []float64{0, 0}, "scale": []float64{1, 1}, "rot": 0,
				"attribs": []any{},
			}
		}
		pts := [][]float64{
			{e.Point10.X, e.Point10.Y}, {e.Point13.X, e.Point13.Y},
			{e.Point14.X, e.Point14.Y}, {e.TextMidpoint.X, e.TextMidpoint.Y},
		}
		return map[string]any{
			"type": "entity", "kind": "polyline", "layer": layer, "handle": fmt.Sprintf("%X", c.Handle),
			"closed": false, "pts": pts, "bulges": []float64{},
		}
	case *entity.EntPolyline2d:
		pts := make([][]float64, 0, len(e.OwnedHandles))
		for _, vh := range e.OwnedHandles {
			if v, ok := v2[vh]; ok {
				pts = append(pts, []float64{v.Position.X, v.Position.Y})
			}
		}
		if len(pts) < 2 {
			return nil
		}
		return map[string]any{
			"type": "entity", "kind": "polyline", "layer": layer, "handle": fmt.Sprintf("%X", c.Handle),
			"closed": e.Flags&1 != 0, "pts": pts, "bulges": []float64{},
		}
	case *entity.EntPolyline3d:
		pts := make([][]float64, 0, len(e.OwnedHandles))
		for _, vh := range e.OwnedHandles {
			if v, ok := v3[vh]; ok {
				pts = append(pts, []float64{v.Position.X, v.Position.Y})
			}
		}
		if len(pts) < 2 {
			return nil
		}
		return map[string]any{
			"type": "entity", "kind": "polyline", "layer": layer, "handle": fmt.Sprintf("%X", c.Handle),
			"closed": false, "pts": pts, "bulges": []float64{},
		}
	case *entity.EntSolid:
		return map[string]any{
			"type": "entity", "kind": "solid", "layer": layer, "handle": fmt.Sprintf("%X", c.Handle),
			"pts": [][]float64{
				{e.P1.X, e.P1.Y}, {e.P2.X, e.P2.Y}, {e.P4.X, e.P4.Y}, {e.P3.X, e.P3.Y},
			},
		}
	case *entity.EntWipeout:
		pts := wipeoutPoints(e)
		if len(pts) < 3 {
			return nil
		}
		return map[string]any{
			"type": "entity", "kind": "polyline", "layer": layer, "handle": fmt.Sprintf("%X", c.Handle),
			"closed": true, "pts": pts, "bulges": []float64{},
		}
	case *entity.EntViewport:
		if e.Width <= 0 || e.Height <= 0 {
			return nil
		}
		return map[string]any{
			"type": "entity", "kind": "viewport", "layer": layer, "handle": fmt.Sprintf("%X", c.Handle),
			"center":    []float64{e.Center.X, e.Center.Y},
			"width":     e.Width,
			"height":    e.Height,
			"view_ctr":  []float64{e.ViewCtr.X, e.ViewCtr.Y},
			"view_size": e.ViewSize,
			"twist":     e.ViewTwist,
		}
	default:
		return nil
	}
}

// entityKindName 返回实体类型名（用于 stats.by_kind）。
func entityKindName(ent any) string {
	switch ent.(type) {
	case *entity.EntLine:
		return "line"
	case *entity.EntCircle:
		return "circle"
	case *entity.EntArc:
		return "arc"
	case *entity.EntPoint:
		return "point"
	case *entity.EntEllipse:
		return "ellipse"
	case *entity.EntLwPolyline:
		return "polyline"
	case *entity.EntText:
		return "text"
	case *entity.EntMText:
		return "mtext"
	case *entity.EntSpline:
		return "spline"
	case *entity.EntInsert:
		return "insert"
	case *entity.EntPolyline2d, *entity.EntPolyline3d:
		return "polyline"
	case *entity.EntProxyEntity:
		return "proxy"
	case *entity.EntVertex2d, *entity.EntVertex3d:
		return "vertex"
	case *entity.EntHatch:
		return "hatch"
	case *entity.EntDimension:
		return "dimension"
	case *entity.EntSolid:
		return "solid"
	case *entity.EntAttrib:
		return "attrib"
	case *entity.EntLeader:
		return "leader"
	case *entity.EntMLine:
		return "mline"
	case *entity.EntRay:
		return "ray"
	case *entity.EntWipeout:
		return "wipeout"
	case *entity.EntMLeader:
		return "mleader"
	case *entity.EntViewport:
		return "viewport"
	case *entity.EntBlockLike:
		return "block_marker"
	case *entity.EntImage:
		return "image"
	case *entity.EntShape:
		return "shape"
	case *entity.EntFace3d:
		return "3dface"
	case *entity.EntTolerance:
		return "tolerance"
	case *entity.EntPolylinePface:
		return "polyline_pface"
	case *entity.EntPolylineMesh:
		return "polyline_mesh"
	case *entity.EntMpolygon:
		return "mpolygon"
	case *entity.EntOle2Frame, *entity.EntOleFrame:
		return "ole"
	case *entity.EntUnderlay:
		return "underlay"
	case *entity.EntHelix:
		return "helix"
	case *entity.EntLight:
		return "light"
	case *entity.EntAcis:
		return "acis"
	default:
		if c, ok := ent.(entity.EntityCommon); ok {
			if v, ok := c.Common().Extra["dxfname"].(string); ok && v != "" {
				return strings.ToLower(v)
			}
			if c.Common().TypeName != "" {
				return strings.ToLower(c.Common().TypeName)
			}
		}
		return "other"
	}
}

// isTchEntity 判断是否为天正（TCH）私有对象：类名或扩展 dxfname 以 TCH 开头/包含 TCH。
func isTchEntity(ent any) bool {
	c, ok := ent.(entity.EntityCommon)
	if !ok {
		return false
	}
	b := c.Common()
	isTchName := func(n string) bool {
		u := strings.ToUpper(strings.TrimSpace(n))
		return strings.HasPrefix(u, "TCH") || strings.HasPrefix(u, "TDB") ||
			strings.HasPrefix(u, "TARCH") || strings.HasPrefix(u, "天正")
	}
	if isTchName(b.TypeName) {
		return true
	}
	if b.Extra != nil {
		if v, ok := b.Extra["dxfname"].(string); ok && isTchName(v) {
			return true
		}
	}
	return false
}

// wipeoutPoints 计算 WIPEOUT 遮罩边界（世界坐标）：裁剪顶点经底图坐标系
// (pt0 + uvec*x + vvec*y) 变换；无裁剪时按图像尺寸取整块矩形。
func wipeoutPoints(e *entity.EntWipeout) [][]float64 {
	toWorld := func(v entity.Point2) []float64 {
		return []float64{
			e.Pt0.X + e.Uvec.X*v.X + e.Vvec.X*v.Y,
			e.Pt0.Y + e.Uvec.Y*v.X + e.Vvec.Y*v.Y,
		}
	}
	var src []entity.Point2
	if e.Clipping && len(e.ClipVerts) >= 2 {
		if e.ClipBoundaryType == 1 && len(e.ClipVerts) >= 2 {
			x1, y1 := e.ClipVerts[0].X, e.ClipVerts[0].Y
			x2, y2 := e.ClipVerts[1].X, e.ClipVerts[1].Y
			loX, hiX := math.Min(x1, x2), math.Max(x1, x2)
			loY, hiY := math.Min(y1, y2), math.Max(y1, y2)
			src = []entity.Point2{{X: loX, Y: loY}, {X: hiX, Y: loY}, {X: hiX, Y: hiY}, {X: loX, Y: hiY}}
		} else {
			src = e.ClipVerts
		}
	}
	if len(src) < 2 {
		w, h := e.ImageSize.X, e.ImageSize.Y
		if w <= 0 || h <= 0 {
			return nil
		}
		src = []entity.Point2{{X: 0, Y: 0}, {X: w, Y: 0}, {X: w, Y: h}, {X: 0, Y: h}}
	}
	out := make([][]float64, 0, len(src))
	for _, v := range src {
		out = append(out, toWorld(v))
	}
	return out
}

// mleaderRows 把 MULTILEADER 展开为普通折线（各引线）与文字行。
func mleaderRows(e *entity.EntMLeader, layer int, handle string, doc *cad.Document) []map[string]any {
	var rows []map[string]any
	for _, ld := range e.Ctx.Leaders {
		added := false
		for _, ln := range ld.Lines {
			if len(ln.Points) < 2 {
				continue
			}
			pts := make([][]float64, 0, len(ln.Points))
			for _, p := range ln.Points {
				pts = append(pts, []float64{p.X, p.Y})
			}
			row := baseRow("polyline", layer, handle)
			row["closed"] = false
			row["pts"] = pts
			row["bulges"] = []float64{}
			rows = append(rows, row)
			added = true
		}
		// 部分导出器只存基准点 + 末引线点（Lines 里仅 1 个点），用两点补引线。
		if !added && ld.HasLastLeaderLinePoint {
			p0 := e.Ctx.Base
			p1 := ld.LastLeaderLinePoint
			if p0.X != p1.X || p0.Y != p1.Y {
				row := baseRow("polyline", layer, handle)
				row["closed"] = false
				row["pts"] = [][]float64{{p0.X, p0.Y}, {p1.X, p1.Y}}
				row["bulges"] = []float64{}
				rows = append(rows, row)
				added = true
			}
		}
		if added && ld.HasDogleg && ld.DoglegLength > 0 {
			p := ld.LastLeaderLinePoint
			dx, dy := ld.DoglegVector.X, ld.DoglegVector.Y
			n := math.Hypot(dx, dy)
			if n > 1e-12 {
				ex := p.X + dx/n*ld.DoglegLength
				ey := p.Y + dy/n*ld.DoglegLength
				row := baseRow("polyline", layer, handle)
				row["closed"] = false
				row["pts"] = [][]float64{{p.X, p.Y}, {ex, ey}}
				row["bulges"] = []float64{}
				rows = append(rows, row)
			}
		}
	}
	if e.Ctx.HasContentTxt {
		t := e.Ctx.Txt
		text := strings.TrimSpace(fixText(drawing.StripMTextFormat(t.DefaultText)))
		if text != "" {
			h := e.Ctx.TextHeight
			if h <= 0 {
				h = 1.0
			}
			rot := t.Rotation
			if rot == 0 {
				rot = math.Atan2(t.Direction.Y, t.Direction.X)
			}
			rows = append(rows, textRow(layer, handle, text, t.Location.X, t.Location.Y, h, rot))
		}
	}
	_ = doc
	return rows
}

// layerRGB 解析图层渲染颜色（复用 go-cad 的取色口径）。
func layerRGB(lc drawing.LayerColor) (int, int, int) {
	if lc.HasTrue {
		low := lc.TrueColor & 0x00FFFFFF
		if low <= 0xFF {
			if r, g, b, ok := drawing.AciColor(uint16(low), true); ok {
				return int(r), int(g), int(b)
			}
		} else {
			r, g, b := drawing.SplitTrueColor(lc.TrueColor)
			return int(r), int(g), int(b)
		}
	}
	if lc.Index != 0 && lc.Index != 256 {
		if r, g, b, ok := drawing.AciColor(lc.Index, true); ok {
			return int(r), int(g), int(b)
		}
	}
	return 255, 255, 255 // 默认白色（CAD 图层 7）
}

// layerCounts 统计每个图层上的实体数（key = 图层句柄的十六进制）。
func layerCounts(doc *cad.Document) map[string]int64 {
	out := map[string]int64{}
	for _, ent := range doc.ModelSpace {
		if c, ok := ent.(entity.EntityCommon); ok {
			out[fmt.Sprintf("%X", c.Common().Layer)]++
		}
	}
	return out
}

// principalRange 主内容分量范围：与 go-cad render 的取景口径一致，
// 在分位粗框内做 64 带直方图，取点数最大的连通带簇（把远处孤立标注簇/
// 异坐标图元分离出去，避免适应全图时主体被稀释成一个小点）。
func principalRange(sorted []float64, lo, hi float64) (float64, float64) {
	const (
		bands                    = 64
		gapBreakNum, gapBreakDen = 3, 20
	)
	span := hi - lo
	if span <= 0 || len(sorted) == 0 {
		return lo, hi
	}
	bw := span / bands
	gapBreak := bands * gapBreakNum / gapBreakDen
	hist := make([]int, bands)
	for _, v := range sorted {
		i := int((v - lo) / bw)
		if i < 0 {
			i = 0
		} else if i >= bands {
			i = bands - 1
		}
		hist[i]++
	}
	bestLo, bestHi, bestN := lo, hi, 0
	curLo, curHi, curN, gap := -1, -1, 0, gapBreak+1
	flush := func(endBand int) {
		if curN > bestN {
			bestLo = lo + float64(curLo)*bw
			bestHi = lo + float64(endBand+1)*bw
			bestN = curN
		}
	}
	for i, c := range hist {
		if c > 0 {
			if gap > gapBreak {
				if curLo >= 0 {
					flush(curHi)
				}
				curLo, curN = i, 0
			}
			curHi = i
			curN += c
			gap = 0
		} else if curLo >= 0 {
			gap++
		}
	}
	if curLo >= 0 {
		flush(curHi)
	}
	if bestN == 0 {
		return lo, hi
	}
	return bestLo, bestHi
}

// extents 用 go-cad 的 Tessellator 展开全部图元（含块递归）后算包围盒：
// 0.5%–99.5% 分位排除天文坐标，再用 principalRange 收紧到主内容分量。
func extents(doc *cad.Document) ([2]float64, [2]float64) {
	// 1) 头部图幅范围（大多数 CAD 软件保存时会更新）——O(1)
	if doc.ExtMin.X != 0 || doc.ExtMin.Y != 0 || doc.ExtMax.X != 0 || doc.ExtMax.Y != 0 {
		minX, minY := doc.ExtMin.X, doc.ExtMin.Y
		maxX, maxY := doc.ExtMax.X, doc.ExtMax.Y
		if maxX > minX && maxY > minY {
			dx, dy := (maxX-minX)*0.05, (maxY-minY)*0.05
			return [2]float64{minX - dx, minY - dy}, [2]float64{maxX + dx, maxY + dy}
		}
	}
	// 2) 简化扫描：只遍历模型空间直属实体，不展开块、不 tessellate
	var xs, ys []float64
	addPt := func(x, y float64) {
		if drawing.Plausible(x, y) {
			xs = append(xs, x)
			ys = append(ys, y)
		}
	}
	for _, e := range doc.ModelSpace {
		switch ent := e.(type) {
		case *entity.EntLine:
			addPt(ent.Start.X, ent.Start.Y)
			addPt(ent.End.X, ent.End.Y)
		case *entity.EntCircle:
			addPt(ent.Center.X, ent.Center.Y)
			addPt(ent.Center.X-ent.Radius, ent.Center.Y-ent.Radius)
			addPt(ent.Center.X+ent.Radius, ent.Center.Y+ent.Radius)
		case *entity.EntArc:
			addPt(ent.Center.X, ent.Center.Y)
		case *entity.EntEllipse:
			addPt(ent.Center.X, ent.Center.Y)
		case *entity.EntPoint:
			addPt(ent.Location.X, ent.Location.Y)
		case *entity.EntLwPolyline:
			for _, v := range ent.Vertices {
				addPt(v.X, v.Y)
			}
		case *entity.EntText:
			addPt(ent.Insertion.X, ent.Insertion.Y)
		case *entity.EntMText:
			addPt(ent.Insertion.X, ent.Insertion.Y)
		case *entity.EntInsert:
			addPt(ent.Position.X, ent.Position.Y)
		}
	}
	if len(xs) >= 4 {
		// 只要两个分位：选择代替整列排序（数值相同，后续 principalRange 与顺序无关）。
		minX, maxX := drawing.QuantileAt(xs, 0.005), drawing.QuantileAt(xs, 0.995)
		minY, maxY := drawing.QuantileAt(ys, 0.005), drawing.QuantileAt(ys, 0.995)
		if maxX-minX > 0 && maxY-minY > 0 {
			minX, maxX = principalRange(xs, minX, maxX)
			minY, maxY = principalRange(ys, minY, maxY)
			dx, dy := (maxX-minX)*0.05, (maxY-minY)*0.05
			return [2]float64{minX - dx, minY - dy}, [2]float64{maxX + dx, maxY + dy}
		}
	}
	// 3) 退化：退回 Tessellator（小图或简化扫描不够用时）
	prims := drawing.NewTessellator(doc).ExpandAll()
	for _, p := range prims {
		switch p.Kind {
		case 0:
			for _, s := range p.Strokes {
				if drawing.Plausible(s.X1, s.Y1) {
					xs = append(xs, s.X1)
					ys = append(ys, s.Y1)
				}
				if drawing.Plausible(s.X2, s.Y2) {
					xs = append(xs, s.X2)
					ys = append(ys, s.Y2)
				}
			}
		case 1:
			if drawing.Plausible(p.Lb.X, p.Lb.Y) {
				xs = append(xs, p.Lb.X)
				ys = append(ys, p.Lb.Y)
			}
		}
	}
	if len(xs) < 4 {
		b := drawing.PrimitivesBounds(prims)
		if b.Invalid() {
			return [2]float64{0, 0}, [2]float64{1, 1}
		}
		return [2]float64{b.MinX, b.MinY}, [2]float64{b.MaxX, b.MaxY}
	}
	minX, maxX := drawing.QuantileAt(xs, 0.005), drawing.QuantileAt(xs, 0.995)
	minY, maxY := drawing.QuantileAt(ys, 0.005), drawing.QuantileAt(ys, 0.995)
	if maxX-minX <= 0 || maxY-minY <= 0 {
		b := drawing.PrimitivesBounds(prims)
		if b.Invalid() {
			return [2]float64{0, 0}, [2]float64{1, 1}
		}
		return [2]float64{b.MinX, b.MinY}, [2]float64{b.MaxX, b.MaxY}
	}
	minX, maxX = principalRange(xs, minX, maxX)
	minY, maxY = principalRange(ys, minY, maxY)
	dx, dy := (maxX-minX)*0.05, (maxY-minY)*0.05
	return [2]float64{minX - dx, minY - dy}, [2]float64{maxX + dx, maxY + dy}
}
