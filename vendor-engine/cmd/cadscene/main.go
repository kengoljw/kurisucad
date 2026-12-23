// cadscene 是 cadview 的侧车命令：把 go-cad 解析出的场景导出为 NDJSON，
// 供 Rust 主进程流式消费。协议见 DEV-DESIGN §5.4。
//
// 命令：
//
//	gocad.exe version --json         输出引擎版本与能力
//	gocad.exe scene <input> --out <scene.ndjson>
//	gocad.exe render <input> --out <file.png|svg|pdf> [--width 2048] [--sheets]
//
// 通用规则：stdout 只放数据；错误走 stderr 一行 JSON；退出码契约见下。
package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"math"
	"os"
	"path/filepath"
	"sort"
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

// 退出码契约（与 cv-engine 对齐）。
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
	if err := f.Close(); err != nil {
		fail(exitWriteFailed, "写盘失败", err.Error())
	}
	if err := os.Rename(tmp, out); err != nil {
		fail(exitWriteFailed, "重命名输出文件失败", err.Error())
	}
}

func cmdRender(args []string) {
	// 手动解析：选项与位置参数可任意顺序。
	var out string
	width := 0
	sheets := false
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
			fmt.Sscanf(args[i+1], "%d", &width)
			i++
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

	opts := cad.RenderOptions{Width: width}
	ext := strings.ToLower(filepath.Ext(out))
	switch {
	case ext == ".svg":
		if sheets {
			if err := writeSheets(out, func() ([]cad.SheetResult, error) {
				return cad.RenderAllSheets(doc, opts, "svg")
			}); err != nil {
				fail(exitWriteFailed, "写 SVG 失败", err.Error())
			}
			return
		}
		data, err := cad.RenderSVG(doc, opts)
		if err != nil {
			fail(exitParseFailed, "渲染 SVG 失败", err.Error())
		}
		if err := os.WriteFile(out, data, 0644); err != nil {
			fail(exitWriteFailed, "写 SVG 失败", err.Error())
		}
	case ext == ".pdf":
		if sheets {
			data, err := cad.RenderSheetsPDF(doc, opts)
			if err != nil {
				fail(exitParseFailed, "渲染 PDF 失败", err.Error())
			}
			if err := os.WriteFile(out, data, 0644); err != nil {
				fail(exitWriteFailed, "写 PDF 失败", err.Error())
			}
			return
		}
		data, err := cad.RenderPDF(doc, opts)
		if err != nil {
			fail(exitParseFailed, "渲染 PDF 失败", err.Error())
		}
		if err := os.WriteFile(out, data, 0644); err != nil {
			fail(exitWriteFailed, "写 PDF 失败", err.Error())
		}
	default: // png
		if sheets {
			if err := writeSheets(out, func() ([]cad.SheetResult, error) {
				return cad.RenderAllSheets(doc, opts, "png")
			}); err != nil {
				fail(exitWriteFailed, "写 PNG 失败", err.Error())
			}
			return
		}
		data, err := cad.RenderPNG(doc, opts)
		if err != nil {
			fail(exitParseFailed, "渲染 PNG 失败", err.Error())
		}
		if err := os.WriteFile(out, data, 0644); err != nil {
			fail(exitWriteFailed, "写 PNG 失败", err.Error())
		}
	}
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
type ndjsonWriter struct {
	f *os.File
}

func (w *ndjsonWriter) line(v any) error {
	b, err := json.Marshal(v)
	if err != nil {
		return err
	}
	_, err = w.f.Write(append(b, '\n'))
	return err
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
	stats := map[string]int64{}
	var serialized, skippedTotal int64
	for _, ent := range doc.ModelSpace {
		if isTchEntity(ent) {
			tchCount++
		}
		if p, ok := ent.(*entity.EntProxyEntity); ok {
			rows := emitProxy(p, layerOf(ent, layerIndex))
			if len(rows) == 0 {
				stats["proxy_empty"]++
			} else {
				stats["proxy"] += int64(len(rows))
			}
			for _, row := range rows {
				if err := w.line(row); err != nil {
					return err
				}
				serialized++
			}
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
		"entities":   int64(len(doc.ModelSpace)),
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
		x, y := e.Insertion.X, e.Insertion.Y
		if (e.HAlign != 0 || e.VAlign != 0) && e.AlignPt != nil {
			x, y = e.AlignPt.X, e.AlignPt.Y
		}
		return map[string]any{
			"type": "entity", "kind": "text", "layer": layer, "handle": fmt.Sprintf("%X", c.Handle),
			"text": fixText(drawing.StripMTextFormat(e.Text)), "at": []float64{x, y},
			"h": e.Height, "rot": e.Rotation, "halign": e.HAlign, "valign": e.VAlign, "style": "",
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
		return map[string]any{
			"type": "entity", "kind": "insert", "layer": layer, "handle": fmt.Sprintf("%X", c.Handle),
			"block": fmt.Sprintf("%X", e.BlockHeader),
			"at":    []float64{e.Position.X, e.Position.Y},
			"scale": []float64{e.Scale.X, e.Scale.Y}, "rot": e.Rotation,
			"attribs": attribs,
		}
	case *entity.EntAttrib:
		return map[string]any{
			"type": "entity", "kind": "text", "layer": layer, "handle": fmt.Sprintf("%X", c.Handle),
			"text": fixText(drawing.StripMTextFormat(e.Text)), "at": []float64{e.Insertion.X, e.Insertion.Y},
			"h": e.Height, "rot": e.Rotation, "halign": e.HAlign, "valign": e.VAlign, "style": "",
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
		return map[string]any{
			"type": "entity", "kind": "hatch", "layer": layer, "handle": fmt.Sprintf("%X", c.Handle),
			"solid": e.SolidFill, "loops": loops,
			"pattern": fixText(e.Name), "angle": e.Angle, "scale": e.ScaleSpacing,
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
	default:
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
		bands             = 64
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
		sort.Float64s(xs)
		sort.Float64s(ys)
		at := func(a []float64, q float64) float64 {
			return a[int(float64(len(a)-1)*q)]
		}
		minX, maxX := at(xs, 0.005), at(xs, 0.995)
		minY, maxY := at(ys, 0.005), at(ys, 0.995)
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
	sort.Float64s(xs)
	sort.Float64s(ys)
	at := func(a []float64, q float64) float64 {
		return a[int(float64(len(a)-1)*q)]
	}
	minX, maxX := at(xs, 0.005), at(xs, 0.995)
	minY, maxY := at(ys, 0.005), at(ys, 0.995)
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

