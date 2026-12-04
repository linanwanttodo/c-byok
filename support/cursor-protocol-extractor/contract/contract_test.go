package contract

import (
	"os"
	"path/filepath"
	"testing"
)

func TestGeneratedBindingsMatchContract(t *testing.T) {
	if gaps := Check(); len(gaps) != 0 {
		t.Fatalf("generated bindings drifted from the Cursor wire contract:\n%v", gaps)
	}
}

func TestValidateProvenanceAcceptsValidHeader(t *testing.T) {
	path := filepath.Join(t.TempDir(), "provenance.json")
	payload := []byte(`{"cursor_version":"0.0.0-test","extracted_at":"2026-01-02T03:04:05Z"}`)
	if err := os.WriteFile(path, payload, 0o600); err != nil {
		t.Fatal(err)
	}
	if err := ValidateProvenance(path); err != nil {
		t.Fatalf("valid provenance rejected: %v", err)
	}
}

func TestValidateProvenanceRejectsMalformedHeader(t *testing.T) {
	path := filepath.Join(t.TempDir(), "provenance.json")
	if err := os.WriteFile(path, []byte(`{"cursor_version":"","extracted_at":"yesterday"}`), 0o600); err != nil {
		t.Fatal(err)
	}
	if err := ValidateProvenance(path); err == nil {
		t.Fatal("malformed provenance accepted")
	}
}

func TestValidateProvenanceAllowsMissingFile(t *testing.T) {
	if err := ValidateProvenance(filepath.Join(t.TempDir(), "absent.json")); err != nil {
		t.Fatalf("missing optional provenance rejected: %v", err)
	}
}
