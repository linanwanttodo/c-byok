package contract

import (
	"strings"
	"testing"

	"google.golang.org/protobuf/proto"
	"google.golang.org/protobuf/reflect/protodesc"
	"google.golang.org/protobuf/reflect/protoregistry"
	"google.golang.org/protobuf/types/descriptorpb"
)

func TestCheckReportsEveryDriftKind(t *testing.T) {
	files := testRegistry(t)
	requirements := []Requirement{
		{Message: "test.v1.Missing", Field: "anything", Number: 1},
		{Message: "test.v1.Parent", Field: "run_request", Number: 1},
		{Message: "test.v1.Parent", Field: "known", Number: 2},
		{Message: "test.v1.Parent", Field: "oneof_free", Number: 5, Oneof: "message"},
	}

	gaps := check(requirements, files.FindDescriptorByName)
	if len(gaps) != 4 {
		t.Fatalf("gaps = %d, want 4:\n%v", len(gaps), gaps)
	}
	joined := strings.Join(gaps, "\n")
	for _, want := range []string{
		"test.v1.Missing: message missing",
		`field renamed to "future_run_request" at number 1`,
		"field number is 3, expected 2",
		`oneof is "none", expected "message"`,
	} {
		if !strings.Contains(joined, want) {
			t.Fatalf("gaps are missing %q:\n%s", want, joined)
		}
	}
}

func TestCheckAcceptsMatchingRequirement(t *testing.T) {
	files := testRegistry(t)
	requirements := []Requirement{{Message: "test.v1.User", Field: "text", Number: 1}}
	if gaps := check(requirements, files.FindDescriptorByName); len(gaps) != 0 {
		t.Fatalf("matching contract reported gaps: %v", gaps)
	}
}

func testRegistry(t *testing.T) *protoregistry.Files {
	t.Helper()
	inOneof := proto.Int32(0)
	file := &descriptorpb.FileDescriptorProto{
		Name:    proto.String("contract_test.proto"),
		Package: proto.String("test.v1"),
		Syntax:  proto.String("proto3"),
		MessageType: []*descriptorpb.DescriptorProto{
			{
				Name: proto.String("Parent"),
				OneofDecl: []*descriptorpb.OneofDescriptorProto{
					{Name: proto.String("message")},
				},
				Field: []*descriptorpb.FieldDescriptorProto{
					testField("future_run_request", 1, inOneof),
					testField("known", 3, nil),
					testField("oneof_free", 5, nil),
				},
			},
			{
				Name:  proto.String("User"),
				Field: []*descriptorpb.FieldDescriptorProto{testField("text", 1, nil)},
			},
		},
	}
	descriptor, err := protodesc.NewFile(file, nil)
	if err != nil {
		t.Fatal(err)
	}
	files := &protoregistry.Files{}
	if err := files.RegisterFile(descriptor); err != nil {
		t.Fatal(err)
	}
	return files
}

func testField(name string, number int32, oneof *int32) *descriptorpb.FieldDescriptorProto {
	field := &descriptorpb.FieldDescriptorProto{
		Name:   proto.String(name),
		Number: proto.Int32(number),
		Label:  descriptorpb.FieldDescriptorProto_LABEL_OPTIONAL.Enum(),
		Type:   descriptorpb.FieldDescriptorProto_TYPE_STRING.Enum(),
	}
	if oneof != nil {
		field.OneofIndex = oneof
	}
	return field
}
