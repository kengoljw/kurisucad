package main

import (
	"os"
	"path/filepath"
	"testing"
)

func TestCheckHeaderVersion(t *testing.T) {
	dir := t.TempDir()
	okFile := filepath.Join(dir, "ok.dwg")
	if err := os.WriteFile(okFile, []byte("AC1032rest"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := checkHeaderVersion(okFile); err != nil {
		t.Fatalf("AC1032 should be accepted: %v", err)
	}
	future := filepath.Join(dir, "future.dwg")
	if err := os.WriteFile(future, []byte("AC1033rest"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := checkHeaderVersion(future); err == nil {
		t.Fatal("AC1033 should be rejected as unsupported future format")
	}
}
