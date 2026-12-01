// extractor_test.go 验证压缩 bundle 的字段、别名、服务和合并提取行为。
package main

import "testing"

// TestParseFieldObjectSupportsShorthandType 验证字段类型简写可以解析。
func TestParseFieldObjectSupportsShorthandType(t *testing.T) {
	field, err := parseFieldObject(`{no:4,name:"file_not_found",kind:"message",T,oneof:"result"}`)
	if err != nil {
		t.Fatalf("parse shorthand T: %v", err)
	}
	if field.T != "T" {
		t.Fatalf("parsed shorthand T as %#v, want T", field.T)
	}
}

// TestWebpackExportAliasResolvesServiceMessageType 验证 Webpack 导出别名可解析服务消息。
func TestWebpackExportAliasResolvesServiceMessageType(t *testing.T) {
	const bundle = `
1:(e,t,n)=>{
  n.d(t,{KS:()=>T,_B:()=>r});
  var r;
  class T {}
  T.typeName="agent.v1.AgentClientMessage";
  n.proto3.util.setEnumType(r,"agent.v1.DiagnosticSeverity",[]);
},
2:(e,t,n)=>{
  var r=n(1);
  const service={typeName:"agent.v1.AgentService",methods:{run:{name:"Run",I:r.KS,O:r.KS,kind:n.MethodKind.BiDiStreaming}}};
}`

	moduleStarts := buildModuleStarts(bundle)
	messages := []Message{{
		TypeName:     "agent.v1.AgentClientMessage",
		VarName:      "T",
		InternalName: "T",
		Package:      "agent.v1",
		Pos:          35,
		ModuleStart:  moduleStartForPos(moduleStarts, 35),
	}}
	enums := []Enum{{
		TypeName:    "agent.v1.DiagnosticSeverity",
		VarName:     "r",
		Package:     "agent.v1",
		Pos:         100,
		ModuleStart: moduleStartForPos(moduleStarts, 100),
	}}

	resolver := newTypeResolver(messages, enums, buildAliasIndex(bundle, moduleStarts), buildWebpackExportAliasIndex(bundle, moduleStarts))
	resolver.moduleImports = buildModuleImportIndex(bundle, moduleStarts)
	typeName, ok := resolver.ResolveTypeName("r.KS", len(bundle)-1, moduleStartForPos(moduleStarts, len(bundle)-1), "agent.v1", "message")
	if !ok {
		t.Fatal("expected webpack export alias to resolve")
	}
	if typeName != "agent.v1.AgentClientMessage" {
		t.Fatalf("resolved r.KS to %q, want agent.v1.AgentClientMessage", typeName)
	}
}

// TestResolverPrefersExpectedKindOverCurrentPackage 验证类型类别优先于当前包候选。
func TestResolverPrefersExpectedKindOverCurrentPackage(t *testing.T) {
	resolver := &TypeResolver{bySymbol: map[string][]symbolDef{
		"nt": {
			{TypeName: "git_forge.v1.GetTagResponse", Kind: "message", Pos: 10, ModuleStart: 1},
			{TypeName: "origin.v1.TeamGroupKind", Kind: "enum", Pos: 20, ModuleStart: 1},
		},
	}}

	typeName, ok := resolver.ResolveTypeName("nt", 30, 1, "origin.v1", "message")
	if !ok {
		t.Fatal("expected cross-package message type to resolve")
	}
	if typeName != "git_forge.v1.GetTagResponse" {
		t.Fatalf("resolved nt to %q, want git_forge.v1.GetTagResponse", typeName)
	}
}

// TestModernFactorySyntaxExtractsInAppAdServiceTypes 验证现代工厂语法提取完整服务类型。
func TestModernFactorySyntaxExtractsInAppAdServiceTypes(t *testing.T) {
	const bundle = `
42:(e,t,n)=>{
  var HasSeenAdRequest=n.makeMessageType("aiserver.v1.HasSeenAdRequest",()=>[{no:1,name:"ad_id",kind:"scalar",T:9}]),
      HasSeenAdResponse=n.makeMessageType("aiserver.v1.HasSeenAdResponse",()=>[{no:1,name:"has_seen",kind:"scalar",T:8}]),
      MarkAdAsSeenResponse=n.makeMessageType("aiserver.v1.MarkAdAsSeenResponse",[]),
      Placement=n.makeEnum("aiserver.v1.InAppAdPlacement",[{no:0,name:"IN_APP_AD_PLACEMENT_UNSPECIFIED",localName:"UNSPECIFIED"}]),
      InAppAdService={typeName:"aiserver.v1.InAppAdService",methods:{hasSeenAd:{name:"HasSeenAd",I:HasSeenAdRequest,O:HasSeenAdResponse,kind:n.MethodKind.Unary},markAdAsSeen:{name:"MarkAdAsSeen",I:HasSeenAdRequest,O:MarkAdAsSeenResponse,kind:n.MethodKind.Unary}}};
}`

	moduleStarts := buildModuleStarts(bundle)
	messages := extractMessages(bundle, moduleStarts)
	enums := extractEnums(bundle, moduleStarts)
	services := extractServices(bundle, moduleStarts)

	if len(messages) != 3 {
		t.Fatalf("extracted %d messages, want 3", len(messages))
	}
	if len(messages[0].Fields) != 1 || messages[0].Fields[0].Name != "ad_id" {
		t.Fatalf("unexpected request fields: %#v", messages[0].Fields)
	}
	if len(enums) != 1 || enums[0].TypeName != "aiserver.v1.InAppAdPlacement" {
		t.Fatalf("unexpected enums: %#v", enums)
	}
	if len(services) != 1 || len(services[0].Methods) != 2 {
		t.Fatalf("unexpected services: %#v", services)
	}

	resolver := newTypeResolver(messages, enums, buildAliasIndex(bundle, moduleStarts), buildWebpackExportAliasIndex(bundle, moduleStarts))
	method := services[0].Methods[0]
	input, inputOK := resolver.ResolveTypeName(method.InputType, services[0].Pos, services[0].ModuleStart, services[0].Package, "message")
	output, outputOK := resolver.ResolveTypeName(method.OutputType, services[0].Pos, services[0].ModuleStart, services[0].Package, "message")
	if !inputOK || input != "aiserver.v1.HasSeenAdRequest" {
		t.Fatalf("resolved input to %q (ok=%v)", input, inputOK)
	}
	if !outputOK || output != "aiserver.v1.HasSeenAdResponse" {
		t.Fatalf("resolved output to %q (ok=%v)", output, outputOK)
	}
}

// TestAssignmentAliasResolvesStandardProtobufType 验证赋值别名解析标准协议类型。
func TestAssignmentAliasResolvesStandardProtobufType(t *testing.T) {
	const bundle = `
1:(e,t,n)=>{
  var Timestamp=class TimestampMessage extends Base{};
  Timestamp.typeName="google.protobuf.Timestamp",Timestamp.fields=n.proto3.util.newFieldList(()=>[]),ua=Timestamp;
  var Request=n.makeMessageType("aiserver.v1.Request",()=>[{no:1,name:"created_at",kind:"message",T:ua}]);
}`

	moduleStarts := buildModuleStarts(bundle)
	messages := extractMessages(bundle, moduleStarts)
	resolver := newTypeResolver(messages, nil, buildAliasIndex(bundle, moduleStarts), nil)

	typeName, ok := resolver.ResolveTypeName("ua", len(bundle)-1, moduleStartForPos(moduleStarts, len(bundle)-1), "aiserver.v1", "message")
	if !ok || typeName != "google.protobuf.Timestamp" {
		t.Fatalf("resolved ua to %q (ok=%v), want google.protobuf.Timestamp", typeName, ok)
	}
}

// TestDeclarationCoverageReportsUnparsedTypesAndIgnoresGoogleTypes 验证覆盖率忽略标准类型并报告遗漏。
func TestDeclarationCoverageReportsUnparsedTypesAndIgnoresGoogleTypes(t *testing.T) {
	const bundle = `
var Request=n.makeMessageType("aiserver.v1.Request",()=>[]);
var Missing=n.makeMessageType("aiserver.v1.Missing",()=>[]);
var Timestamp=n.makeMessageType("google.protobuf.Timestamp",()=>[]);
var Service={typeName:"aiserver.v1.TestService",methods:{}};
`
	messages := []Message{{TypeName: "aiserver.v1.Request"}}
	services := []Service{{TypeName: "aiserver.v1.TestService"}}

	declared, extracted, missing := declarationCoverage(bundle, messages, nil, services)
	if declared != 3 || extracted != 2 {
		t.Fatalf("coverage=%d/%d, want 2/3", extracted, declared)
	}
	if len(missing) != 1 || missing[0] != "aiserver.v1.Missing" {
		t.Fatalf("unexpected missing declarations: %#v", missing)
	}
}

// TestExtractServicesSupportsAnonymousDescriptors 验证匿名服务描述符可以提取。
func TestExtractServicesSupportsAnonymousDescriptors(t *testing.T) {
	const bundle = `services.push({typeName:"aiserver.v1.FileSyncService",methods:{sync:{name:"Sync",I:Request,O:Response,kind:n.MethodKind.Unary}}})`
	services := extractServices(bundle, nil)
	if len(services) != 1 || services[0].TypeName != "aiserver.v1.FileSyncService" {
		t.Fatalf("unexpected services: %#v", services)
	}
	if len(services[0].Methods) != 1 || services[0].Methods[0].Name != "Sync" {
		t.Fatalf("unexpected methods: %#v", services[0].Methods)
	}
}

// TestMergeMessagesPrefersPrimaryBundleAndKeepsSupplementalTypes 验证合并优先主 bundle 并保留补充类型。
func TestMergeMessagesPrefersPrimaryBundleAndKeepsSupplementalTypes(t *testing.T) {
	primary := Message{
		TypeName: "aiserver.v1.Shared",
		Fields:   []Field{{No: 1, Name: "primary", Kind: "scalar", T: 9}},
	}
	supplemental := Message{
		TypeName: "aiserver.v1.Shared",
		Fields:   []Field{{No: 1, Name: "supplemental", Kind: "scalar", T: 9}},
	}
	legacy := Message{TypeName: "aiserver.v1.LegacyOnly"}

	merged := mergeMessagesByTypeName([]Message{primary, supplemental, legacy})
	if len(merged) != 2 {
		t.Fatalf("merged %d messages, want 2", len(merged))
	}
	if merged[0].Fields[0].Name != "primary" {
		t.Fatalf("duplicate type did not preserve primary definition: %#v", merged[0])
	}
	if merged[1].TypeName != "aiserver.v1.LegacyOnly" {
		t.Fatalf("supplemental-only type missing: %#v", merged)
	}
}

// TestParseFieldObjectReadsExponentFieldNumber 验证 1e3 形式的字段编号。
func TestParseFieldObjectReadsExponentFieldNumber(t *testing.T) {
	field, err := parseFieldObject(`{no:1e3,name:"uploaded",kind:"message",T:W,oneof:"result"}`)
	if err != nil {
		t.Fatalf("parse exponent field number: %v", err)
	}
	if field.No != 1000 {
		t.Fatalf("field no = %d, want 1000", field.No)
	}
}

// TestParseMapFieldResolvesEnumValue 验证 map 值类型使用 getEnumType 时提取枚举符号。
func TestParseMapFieldResolvesEnumValue(t *testing.T) {
	field, err := parseFieldObject(`{no:4,name:"viewer_match_by_owner",kind:"map",K:9,V:{kind:"enum",T:v.getEnumType(wql)}}`)
	if err != nil {
		t.Fatalf("parse map enum value: %v", err)
	}
	if field.MapValueKind != "enum" || field.MapValueT != "wql" {
		t.Fatalf("map value = %q/%v, want enum/wql", field.MapValueKind, field.MapValueT)
	}
}

// TestBuildModuleStartsRecognizesNamedModules 验证新版命名模块边界。
func TestBuildModuleStartsRecognizesNamedModules(t *testing.T) {
	const bundle = `x=P({"agent_service_connectweb.js"(){"use strict";}, "other.js"(){var a=1}})`
	starts := buildModuleStarts(bundle)
	if len(starts) != 2 {
		t.Fatalf("module starts = %d, want 2", len(starts))
	}
}

// TestBundlePriorityOrdersMainBundlesFirst 验证主工作台 bundle 的合并优先级最高。
func TestBundlePriorityOrdersMainBundlesFirst(t *testing.T) {
	main := bundlePriority("/cursor/out/vs/workbench/workbench.desktop.main.js")
	host := bundlePriority("/cursor/out/vs/workbench/api/node/extensionHostProcess.js")
	extension := bundlePriority("/cursor/extensions/cursor-agent-exec/dist/main.js")
	if !(main < host && host < extension) {
		t.Fatalf("unexpected priorities: main=%d host=%d extension=%d", main, host, extension)
	}
}

// compactDescriptorBundle 提供 protobuf-es v1 紧凑描述符的合成样本。
const compactDescriptorBundle = `var t={100(t,r,e){"use strict";const i="aiserver.v1.";` +
	`class B extends s.HL{static get runtime(){return 1}static $p(){return i}}` +
	`var E=(0,s.QT)(r.proto3,i,"Kind",[[0,"KIND_UNSPECIFIED"],[1,"KIND_A"]]);` +
	`class A extends B{static $(){return["BidiRequestId|1 request_id 9"]}}` +
	`class C extends B{static $(){return["BidiAppendRequest|1 data 9|2 request_id #0|3 append_seqno 3|4 data_binary 12",A]}}` +
	`class D extends B{static $(){return["BidiAppendResponse"]}}` +
	`class F extends B{static $(){return["Thing|1 kind #1|2 name 9 result|3 tags 9*|4 opt 5?|5 attrs 9,#1|6 broken #9",A,E]}}}}`

// TestExtractCompactDescriptorMessages 验证紧凑描述符解析消息、依赖与修饰符。
func TestExtractCompactDescriptorMessages(t *testing.T) {
	moduleStarts := buildModuleStarts(compactDescriptorBundle)
	messages := extractMessages(compactDescriptorBundle, moduleStarts)

	byName := make(map[string]Message, len(messages))
	for _, message := range messages {
		byName[message.TypeName] = message
	}
	if len(messages) != 4 {
		t.Fatalf("extracted %d messages, want 4: %#v", len(messages), byName)
	}

	appendRequest, ok := byName["aiserver.v1.BidiAppendRequest"]
	if !ok {
		t.Fatal("missing aiserver.v1.BidiAppendRequest")
	}
	if appendRequest.Package != "aiserver.v1" || appendRequest.VarName != "C" {
		t.Fatalf("unexpected BidiAppendRequest metadata: %#v", appendRequest)
	}
	if len(appendRequest.Fields) != 4 {
		t.Fatalf("BidiAppendRequest fields = %d, want 4", len(appendRequest.Fields))
	}
	requestID := appendRequest.Fields[1]
	if requestID.Name != "request_id" || requestID.Kind != "message" || requestID.T != "A" {
		t.Fatalf("request_id field = %#v, want message ref A", requestID)
	}
	if _, ok := byName["aiserver.v1.BidiAppendResponse"]; !ok {
		t.Fatal("missing aiserver.v1.BidiAppendResponse")
	}

	thing := byName["aiserver.v1.Thing"]
	if len(thing.Fields) != 5 {
		t.Fatalf("Thing fields = %d, want 5 (malformed ref skipped)", len(thing.Fields))
	}
	if thing.Fields[0].Kind != "enum" || thing.Fields[0].T != "E" {
		t.Fatalf("kind field = %#v, want enum ref E", thing.Fields[0])
	}
	if thing.Fields[1].Oneof != "result" {
		t.Fatalf("name field oneof = %q, want result", thing.Fields[1].Oneof)
	}
	if !thing.Fields[2].Repeated {
		t.Fatalf("tags field should be repeated: %#v", thing.Fields[2])
	}
	if !thing.Fields[3].Opt {
		t.Fatalf("opt field should be optional: %#v", thing.Fields[3])
	}
	attrs := thing.Fields[4]
	if attrs.Kind != "map" || attrs.MapKey != 9 || attrs.MapValueKind != "enum" || attrs.MapValueT != "E" {
		t.Fatalf("attrs field = %#v, want map<string, enum E>", attrs)
	}
}

// TestExtractCompactDescriptorEnum 验证 QT 枚举声明解析。
func TestExtractCompactDescriptorEnum(t *testing.T) {
	moduleStarts := buildModuleStarts(compactDescriptorBundle)
	enums := extractEnums(compactDescriptorBundle, moduleStarts)

	if len(enums) != 1 {
		t.Fatalf("extracted %d enums, want 1: %#v", len(enums), enums)
	}
	enum := enums[0]
	if enum.TypeName != "aiserver.v1.Kind" || enum.VarName != "E" || enum.Package != "aiserver.v1" {
		t.Fatalf("unexpected enum metadata: %#v", enum)
	}
	if len(enum.Values) != 2 || enum.Values[1].Name != "KIND_A" || enum.Values[1].No != 1 {
		t.Fatalf("unexpected enum values: %#v", enum.Values)
	}
}

// TestParseCompactFieldRejectsMalformedInput 验证非法字段不会产生无效类型。
func TestParseCompactFieldRejectsMalformedInput(t *testing.T) {
	ctx := newCompactContext(compactDescriptorBundle, buildModuleStarts(compactDescriptorBundle))
	cases := []struct {
		name    string
		segment string
		deps    []string
	}{
		{name: "missing type", segment: "1 name", deps: nil},
		{name: "bad number", segment: "x name 9", deps: nil},
		{name: "bad name", segment: "1 9bad 9", deps: nil},
		{name: "ref out of range", segment: "1 name #3", deps: []string{"A"}},
		{name: "bad scalar", segment: "1 name zz", deps: nil},
		{name: "bad modifier", segment: "1 name 9 9bad", deps: nil},
	}
	for _, testCase := range cases {
		if _, err := parseCompactField(testCase.segment, testCase.deps, ctx, 0); err == nil {
			t.Fatalf("%s: expected error for %q", testCase.name, testCase.segment)
		}
	}
}

// TestParseCompactFieldReadsJSONNameAndTrailingModifier 验证 =jsonName 与尾随修饰符。
func TestParseCompactFieldReadsJSONNameAndTrailingModifier(t *testing.T) {
	ctx := newCompactContext(compactDescriptorBundle, buildModuleStarts(compactDescriptorBundle))

	field, err := parseCompactField(`2 display_name 9? =displayName`, nil, ctx, 0)
	if err != nil {
		t.Fatalf("parse optional field: %v", err)
	}
	if field.Name != "display_name" || !field.Opt || field.No != 2 {
		t.Fatalf("unexpected field: %#v", field)
	}

	field, err = parseCompactField(`3 items #0*`, []string{"A"}, ctx, 0)
	if err != nil {
		t.Fatalf("parse repeated ref: %v", err)
	}
	if !field.Repeated || field.Kind != "message" || field.T != "A" {
		t.Fatalf("unexpected repeated ref: %#v", field)
	}
}

// TestBuildModuleStartsRecognizesMethodShorthand 验证对象方法简写模块边界。
func TestBuildModuleStartsRecognizesMethodShorthand(t *testing.T) {
	const bundle = `var t={8055(t){var a=1},1607(t,r,e){"use strict";var b=2}}`
	starts := buildModuleStarts(bundle)
	if len(starts) != 2 {
		t.Fatalf("module starts = %d, want 2", len(starts))
	}
}
