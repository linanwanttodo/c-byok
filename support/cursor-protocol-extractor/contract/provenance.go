package contract

import (
	"encoding/json"
	"fmt"
	"os"
	"time"
)

// Provenance records which Cursor build produced the extracted protocol.
type Provenance struct {
	CursorVersion string `json:"cursor_version"`
	ExtractedAt   string `json:"extracted_at"`
	ProtocVersion string `json:"protoc_version,omitempty"`
}

// ReadProvenance decodes an optional extraction header.
func ReadProvenance(path string) (Provenance, error) {
	payload, err := os.ReadFile(path)
	if err != nil {
		return Provenance{}, err
	}
	var provenance Provenance
	if err := json.Unmarshal(payload, &provenance); err != nil {
		return Provenance{}, fmt.Errorf("decode provenance: %w", err)
	}
	return provenance, nil
}

// ValidateProvenance checks the header shape. A missing file is not an error;
// the header is optional and only meaningful when someone recorded it.
func ValidateProvenance(path string) error {
	provenance, err := ReadProvenance(path)
	if os.IsNotExist(err) {
		return nil
	}
	if err != nil {
		return err
	}
	if provenance.CursorVersion == "" || provenance.CursorVersion == "unknown" {
		return fmt.Errorf("provenance: cursor_version is empty or unknown")
	}
	if _, err := time.Parse(time.RFC3339, provenance.ExtractedAt); err != nil {
		return fmt.Errorf("provenance: extracted_at is not RFC3339: %w", err)
	}
	return nil
}
