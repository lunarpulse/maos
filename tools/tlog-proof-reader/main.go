// Command tlogproof is the third-party reader of an inclusion-proof export (E37 story 37.8, OD-6): it checks a
// `.tlog-proof` with torchwood, a C2SP implementation that shares no code with MAOS.
//
//	tlogproof <proof.tlog-proof> <trust.json> [<witness-policy.txt>]
//
// It verifies the Host's checkpoint signature, the witness quorum of the policy when one is given, and the
// inclusion of the leaf hash the proof names. It cannot bind that hash to the record beside it: that needs the
// MAOS leaf rules, which only verify.py and the Host have.
package main

import (
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"os"
	"slices"
	"strings"

	"filippo.io/torchwood"
	"golang.org/x/mod/sumdb/tlog"
)

type trustFile struct {
	Keys []struct {
		Vkey string   `json:"vkey"`
		Use  []string `json:"use"`
	} `json:"keys"`
}

func leafHash(proof string) (tlog.Hash, error) {
	for _, line := range strings.Split(proof, "\n") {
		encoded, ok := strings.CutPrefix(line, "extra ")
		if !ok {
			continue
		}
		raw, err := base64.StdEncoding.DecodeString(encoded)
		if err != nil {
			return tlog.Hash{}, err
		}
		var record struct {
			LeafHash string `json:"leaf_hash"`
		}
		if err := json.Unmarshal(raw, &record); err != nil {
			return tlog.Hash{}, err
		}
		bytes, err := hex.DecodeString(record.LeafHash)
		if err != nil || len(bytes) != tlog.HashSize {
			return tlog.Hash{}, fmt.Errorf("leaf_hash is not 32 bytes of hex")
		}
		return tlog.Hash(bytes), nil
	}
	return tlog.Hash{}, fmt.Errorf("the proof has no extra line")
}

func run(args []string) error {
	if len(args) != 2 && len(args) != 3 {
		return fmt.Errorf("usage: tlogproof <proof> <trust.json> [<witness-policy>]")
	}
	proof, err := os.ReadFile(args[0])
	if err != nil {
		return err
	}
	raw, err := os.ReadFile(args[1])
	if err != nil {
		return err
	}
	var trust trustFile
	if err := json.Unmarshal(raw, &trust); err != nil {
		return err
	}
	policy := ""
	for _, key := range trust.Keys {
		if slices.Contains(key.Use, "checkpoint") {
			policy += "log " + key.Vkey + "\n"
		}
	}
	// Without a log line torchwood would require no signature of the log at all.
	if policy == "" {
		return fmt.Errorf("the trust file pins no checkpoint key")
	}
	if len(args) == 3 {
		witnesses, err := os.ReadFile(args[2])
		if err != nil {
			return err
		}
		policy += string(witnesses)
	} else {
		policy += "quorum none\n"
	}
	parsed, err := torchwood.ParsePolicy([]byte(policy))
	if err != nil {
		return err
	}
	hash, err := leafHash(string(proof))
	if err != nil {
		return err
	}
	return torchwood.VerifyProof(parsed, hash, proof)
}

func main() {
	if err := run(os.Args[1:]); err != nil {
		fmt.Fprintln(os.Stderr, "tlogproof:", err)
		os.Exit(1)
	}
}
