// spatial_filter.go 解析 SPATIAL_FILTER（块参照 XCLIP 裁剪边界）对象。
//
// 布局对照 LibreDWG dwg2.spec DWG_OBJECT(SPATIAL_FILTER)：
// num_clip_verts BS → N×(2RD) → extrusion 3BD → origin 3BD →
// display_boundary_on BS → front_clip_on BS [+BD] → back_clip_on BS [+BD] →
// inverse_transform 12×BD → transform 12×BD。
package drawing

import (
	"fmt"
	"math"
	"os"

	"github.com/unitedrhino/go-cad/internal/bitstream"
	"github.com/unitedrhino/go-cad/internal/container"
	"github.com/unitedrhino/go-cad/internal/object"
	"github.com/unitedrhino/go-cad/internal/objrec"
)

// SpatialFilter 块参照的空间裁剪过滤器（XCLIP 边界与变换矩阵）。
type SpatialFilter struct {
	ClipVerts        [][2]float64
	Extrusion        [3]float64
	Origin           [3]float64
	DisplayBoundary  bool
	FrontClipOn      bool
	FrontClipZ       float64
	BackClipOn       bool
	BackClipZ        float64
	InverseTransform [12]float64
	Transform        [12]float64
}

// DecodeSpatialFilter 解码 SPATIAL_FILTER 对象。
func DecodeSpatialFilter(r *bitstream.BitStream, rec *objrec.ObjectRecord, h objrec.ObjHeader, ver container.DwgVersion) (*SpatialFilter, error) {
	var sf SpatialFilter
	r.SetBitPos(h.DataStartBit)
	// 非实体对象的公共数据头（与 DICTIONARY 解码同构）：
	// [R2000/R2004/R2007] RL bitsize → H handle → EED 链 →
	// [R13/R14] RL bitsize → BL reactors → [R2004+] B xdic_missing →
	// [R2013+] B has_ds_data，随后才是 SPATIAL_FILTER 专有字段。
	if ver == container.VerR2000 || ver == container.VerR2004 || ver == container.VerR2007 {
		if _, err := object.ReadInlineBitsize(r); err != nil {
			return nil, err
		}
	}
	if _, err := r.ReadH(); err != nil {
		return nil, err
	}
	if _, err := object.SkipEEDChainCollect(r); err != nil {
		return nil, err
	}
	if ver == container.VerR13 || ver == container.VerR14 {
		if _, err := object.ReadInlineBitsize(r); err != nil {
			return nil, err
		}
	}
	if _, err := r.ReadBL(); err != nil { // reactors
		return nil, err
	}
	if ver >= container.VerR2004 {
		if _, err := r.ReadB(); err != nil { // xdic missing
			return nil, err
		}
	}
	if ver >= container.VerR2013 {
		if _, err := r.ReadB(); err != nil { // has_ds_data
			return nil, err
		}
	}
	n, err := r.ReadBS()
	if err != nil {
		return nil, err
	}
	if n > 10000 {
		return nil, fmt.Errorf("cad: SPATIAL_FILTER 裁剪顶点数异常 %d", n)
	}
	sf.ClipVerts = make([][2]float64, 0, n)
	for i := 0; i < int(n); i++ {
		x, y, e := r.Read2RD()
		if e != nil {
			return nil, e
		}
		if math.IsNaN(x) || math.IsNaN(y) || math.IsInf(x, 0) || math.IsInf(y, 0) {
			return nil, fmt.Errorf("cad: SPATIAL_FILTER 顶点非有限值")
		}
		sf.ClipVerts = append(sf.ClipVerts, [2]float64{x, y})
	}
	if sf.Extrusion[0], sf.Extrusion[1], sf.Extrusion[2], err = r.Read3BD(); err != nil {
		return nil, err
	}
	if sf.Origin[0], sf.Origin[1], sf.Origin[2], err = r.Read3BD(); err != nil {
		return nil, err
	}
	if b, e := r.ReadBS(); e != nil {
		return nil, e
	} else {
		sf.DisplayBoundary = b != 0
	}
	if b, e := r.ReadBS(); e != nil {
		return nil, e
	} else {
		sf.FrontClipOn = b != 0
	}
	if sf.FrontClipOn {
		if sf.FrontClipZ, err = r.ReadBD(); err != nil {
			return nil, err
		}
	}
	if b, e := r.ReadBS(); e != nil {
		return nil, e
	} else {
		sf.BackClipOn = b != 0
	}
	if sf.BackClipOn {
		if sf.BackClipZ, err = r.ReadBD(); err != nil {
			return nil, err
		}
	}
	for i := range sf.InverseTransform {
		if sf.InverseTransform[i], err = r.ReadBD(); err != nil {
			return nil, err
		}
	}
	for i := range sf.Transform {
		if sf.Transform[i], err = r.ReadBD(); err != nil {
			return nil, err
		}
	}
	return &sf, nil
}

// loadSpatialFilters 先从已解码的 DICTIONARY 图收集 SPATIAL 项句柄，再对
// 这些句柄二次解析 SPATIAL_FILTER（避免依赖类名表把 ≥500 类对象路由）。
func (d *Document) loadSpatialFilters(objectsData []byte, refs []objrec.ObjectRef, r2010 bool) {
	handles := map[uint64]bool{}
	for _, outer := range d.Dictionaries {
		var filterHandle uint64
		for i, txt := range outer.Texts {
			if txt == "ACAD_FILTER" && i < len(outer.ItemHandles) {
				filterHandle = outer.ItemHandles[i]
				break
			}
		}
		if filterHandle == 0 {
			continue
		}
		inner := d.Dictionaries[filterHandle]
		if inner == nil {
			continue
		}
		for i, txt := range inner.Texts {
			if txt == "SPATIAL" && i < len(inner.ItemHandles) {
				handles[inner.ItemHandles[i]] = true
				break
			}
		}
	}
	if len(handles) == 0 {
		return
	}
	if d.SpatialFilters == nil {
		d.SpatialFilters = make(map[uint64]*SpatialFilter)
	}
	for _, ref := range refs {
		if !handles[ref.Handle] {
			continue
		}
		rec, err := objrec.ParseObjectRecord(objectsData, ref, r2010)
		if err != nil {
			continue
		}
		h, err := objrec.ParseObjHeader(rec)
		if err != nil {
			continue
		}
		if sf, err := DecodeSpatialFilter(rec.BodyBitStream(), rec, h, d.Ver); err == nil {
			d.SpatialFilters[ref.Handle] = sf
		} else if os.Getenv("CAD_DECODE_DBG") != "" {
			fmt.Fprintf(os.Stderr, "[spatial] h=%X err=%v\n", ref.Handle, err)
		}
	}
}

// resolveSpatialFilters 从 DICTIONARY 图关联每个 INSERT 的 SPATIAL_FILTER：
// INSERT 的扩展字典 → ACAD_FILTER 字典 → SPATIAL 项 → SPATIAL_FILTER 对象。
func (d *Document) resolveSpatialFilters() map[uint64]*SpatialFilter {
	if len(d.SpatialFilters) == 0 || len(d.Dictionaries) == 0 {
		return nil
	}
	out := make(map[uint64]*SpatialFilter)
	for _, outer := range d.Dictionaries {
		// 扩展字典的 owner 是 INSERT 句柄，键为 ACAD_FILTER
		var filterHandle uint64
		for i, txt := range outer.Texts {
			if txt == "ACAD_FILTER" && i < len(outer.ItemHandles) {
				filterHandle = outer.ItemHandles[i]
				break
			}
		}
		if filterHandle == 0 {
			continue
		}
		inner := d.Dictionaries[filterHandle]
		if inner == nil {
			continue
		}
		var sfHandle uint64
		for i, txt := range inner.Texts {
			if txt == "SPATIAL" && i < len(inner.ItemHandles) {
				sfHandle = inner.ItemHandles[i]
				break
			}
		}
		if sfHandle == 0 {
			continue
		}
		if sf := d.SpatialFilters[sfHandle]; sf != nil {
			out[outer.Owner] = sf
		}
	}
	return out
}
