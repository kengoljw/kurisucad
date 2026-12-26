package drawing

import (
	"math"
	"math/rand"
	"sort"
	"testing"
)

// QuantileAt 必须与旧实现「sort.Float64s 后按下标取值」数值完全一致。
func TestQuantileAtMatchesSortIndex(t *testing.T) {
	reference := func(xs []float64, q float64) float64 {
		s := append([]float64(nil), xs...)
		sort.Float64s(s)
		k := int(float64(len(s)-1) * q)
		if k < 0 {
			k = 0
		}
		if k >= len(s) {
			k = len(s) - 1
		}
		return s[k]
	}

	cases := []struct {
		name string
		xs   []float64
	}{
		{"single", []float64{3.5}},
		{"two", []float64{9.0, 1.0}},
		{"three", []float64{3.0, 1.0, 2.0}},
		{"four", []float64{4.0, 1.0, 3.0, 2.0}},
		{"duplicates", []float64{5.0, 5.0, 5.0, 1.0, 5.0, 5.0}},
		{"with_nan", []float64{3.0, math.NaN(), 1.0, 2.0, math.NaN()}},
		{"with_inf", []float64{3.0, math.Inf(1), 1.0, math.Inf(-1), 2.0}},
	}
	for _, c := range cases {
		for _, q := range []float64{0.0, 0.005, 0.5, 0.995, 1.0} {
			got := QuantileAt(c.xs, q)
			want := reference(c.xs, q)
			if got != want && !(math.IsNaN(got) && math.IsNaN(want)) {
				t.Errorf("%s q=%v: got %v want %v", c.name, q, got, want)
			}
		}
	}

	// 随机有限数据（含重复），多种长度与分位。
	rng := rand.New(rand.NewSource(1))
	for n := 1; n <= 2000; n += 37 {
		xs := make([]float64, n)
		for i := range xs {
			xs[i] = float64(rng.Intn(1000)) + rng.Float64()
		}
		for _, q := range []float64{0.005, 0.25, 0.5, 0.995} {
			got := QuantileAt(xs, q)
			want := reference(xs, q)
			if got != want {
				t.Fatalf("random n=%d q=%v: got %v want %v", n, q, got, want)
			}
		}
	}
}
