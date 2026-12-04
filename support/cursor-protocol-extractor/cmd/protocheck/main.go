// Command protocheck reports generated Cursor protobuf drift.
package main

import (
	"flag"
	"fmt"
	"os"

	"github.com/leookun/cursor-byok/cursor-proto/contract"
)

func main() {
	provenancePath := flag.String("provenance", "", "optional extraction provenance JSON to validate")
	requireVersion := flag.Bool("require-version", false, "fail when the provenance header is missing")
	flag.Parse()

	gaps := contract.Check()
	if len(gaps) != 0 {
		fmt.Fprintf(os.Stderr, "Cursor protocol drift: %d gap(s)\n", len(gaps))
		for _, gap := range gaps {
			fmt.Fprintf(os.Stderr, "  %s\n", gap)
		}
	} else {
		fmt.Printf("OK: %d contract requirements present\n", len(contract.Requirements()))
	}

	versionOK := true
	if *provenancePath != "" {
		if err := contract.ValidateProvenance(*provenancePath); err != nil {
			fmt.Fprintf(os.Stderr, "provenance invalid: %v\n", err)
			versionOK = false
		} else if provenance, err := contract.ReadProvenance(*provenancePath); err == nil {
			fmt.Printf("provenance: Cursor %s extracted %s\n", provenance.CursorVersion, provenance.ExtractedAt)
		} else if *requireVersion {
			fmt.Fprintf(os.Stderr, "provenance missing: %v\n", err)
			versionOK = false
		}
	} else if *requireVersion {
		fmt.Fprintln(os.Stderr, "provenance missing: -provenance was not provided")
		versionOK = false
	}

	if len(gaps) != 0 || !versionOK {
		os.Exit(1)
	}
}
