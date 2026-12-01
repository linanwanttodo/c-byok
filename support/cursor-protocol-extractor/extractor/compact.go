// compact.go 解析 protobuf-es v1 的紧凑静态描述符。
// 形式为 static $(){return["Message|1 field 9|2 ref #0", DepA]}，
// 其中 #N 引用 $() 返回数组后续的元素，枚举由 QT(proto3,"pkg.","Name",[[no,"NAME"]]) 声明。
package main

import (
	"errors"
	"fmt"
	"regexp"
	"sort"
	"strings"
)

var (
	// compactDescriptorRe 定位紧凑消息描述符的数组起点。
	compactDescriptorRe = regexp.MustCompile(`static \$\(\)\s*\{\s*return\s*\[`)
	// compactClassRe 定位消息类的名称与基类，用于回溯所属协议包。
	compactClassRe = regexp.MustCompile(`class\s+([\w$]+)\s+extends\s+([\w$.]+)\s*\{`)
	// compactPkgRe 读取基类或消息类上声明的协议包前缀。
	compactPkgRe = regexp.MustCompile(`static \$p\(\)\s*\{\s*return\s*([^}]+?)\s*\}`)
	// compactConstRe 读取模块内的字符串常量，用于解析 $p 返回的变量。
	compactConstRe = regexp.MustCompile(`(?:^|[^\w$.])([\w$]+)\s*=\s*"([^"]*)"`)
	// compactTupleConstRe 读取形如 v=(r.MethodKind.Unary,...,"pkg.") 的元组常量，
	// 压缩 bundle 会把协议包前缀与其他常量打包成逗号元组。
	compactTupleConstRe = regexp.MustCompile(`(?:^|[^\w$.])([\w$]+)\s*=\s*\([^()]*"((?:\w+\.)+)"[^()]*\)`)
	// compactEnumCallRe 匹配 QT 枚举声明调用，捕获变量名、包前缀和枚举名。
	compactEnumCallRe = regexp.MustCompile(`([\w$]+)\s*=\s*(?:\(\s*0\s*,\s*[\w$]+\.QT\s*\)|[\w$]+\.QT)\s*\(\s*[\w$.]+\s*,\s*(?:"([^"]+)"|([\w$]+))\s*,\s*"([^"]+)"\s*,\s*\[`)
	// compactEnumPairRe 读取 QT 枚举值数组中的 [编号, 名称] 对。
	compactEnumPairRe = regexp.MustCompile(`\[\s*(\d+)\s*,\s*"([^"]+)"\s*\]`)
	// compactIdentRe 判断依赖表达式是否为简单标识符。
	compactIdentRe = regexp.MustCompile(`^[A-Za-z_$][\w$]*$`)
	// compactLegacyEnumVarRe 收集 setEnumType 声明的枚举变量，用于依赖分类。
	compactLegacyEnumVarRe = regexp.MustCompile(`setEnumType\s*\(\s*([\w$]+)\s*,`)
	// compactFactoryEnumVarRe 收集 makeEnum 声明的枚举变量，用于依赖分类。
	compactFactoryEnumVarRe = regexp.MustCompile(`([\w$]+)\s*=\s*[\w$.]+\.makeEnum\s*\(`)
)

// compactClassDef 记录紧凑消息类的位置、基类与协议包表达式。
type compactClassDef struct {
	start       int
	end         int
	name        string
	base        string
	moduleStart int
	pkgExpr     string
}

// compactContext 提供模块作用域内的类、常量和枚举索引。
type compactContext struct {
	text          string
	moduleStarts  []int
	classes       []*compactClassDef
	classByModule map[int]map[string]*compactClassDef
	consts        map[int]map[string]string
	enumVars      map[int]map[string]bool
	allEnumVars   map[string]bool
	allClasses    map[string]bool
}

// newCompactContext 扫描类定义、模块常量和枚举变量。
func newCompactContext(text string, moduleStarts []int) *compactContext {
	starts := normalizeModuleStarts(moduleStarts)
	ctx := &compactContext{
		text:          text,
		moduleStarts:  starts,
		classByModule: make(map[int]map[string]*compactClassDef),
		consts:        buildCompactConsts(text, starts),
		enumVars:      make(map[int]map[string]bool),
		allEnumVars:   make(map[string]bool),
		allClasses:    make(map[string]bool),
	}

	for _, match := range compactClassRe.FindAllStringSubmatchIndex(text, -1) {
		openBrace := match[1] - 1
		end := findMatchingBrace(text, openBrace)
		if end < 0 {
			continue
		}
		class := &compactClassDef{
			start:       match[0],
			end:         end,
			name:        text[match[2]:match[3]],
			base:        text[match[4]:match[5]],
			moduleStart: moduleStartForPos(starts, match[0]),
		}
		if pkgMatch := compactPkgRe.FindStringSubmatch(text[class.start:class.end]); pkgMatch != nil {
			class.pkgExpr = strings.TrimSpace(pkgMatch[1])
		}
		ctx.classes = append(ctx.classes, class)
		ctx.allClasses[class.name] = true
		if ctx.classByModule[class.moduleStart] == nil {
			ctx.classByModule[class.moduleStart] = make(map[string]*compactClassDef)
		}
		ctx.classByModule[class.moduleStart][class.name] = class
	}
	sort.Slice(ctx.classes, func(i, j int) bool { return ctx.classes[i].start < ctx.classes[j].start })

	for _, match := range compactEnumCallRe.FindAllStringSubmatchIndex(text, -1) {
		moduleStart := moduleStartForPos(starts, match[0])
		name := text[match[2]:match[3]]
		if ctx.enumVars[moduleStart] == nil {
			ctx.enumVars[moduleStart] = make(map[string]bool)
		}
		ctx.enumVars[moduleStart][name] = true
		ctx.allEnumVars[name] = true
	}
	for _, re := range []*regexp.Regexp{compactLegacyEnumVarRe, compactFactoryEnumVarRe} {
		for _, match := range re.FindAllStringSubmatch(text, -1) {
			ctx.allEnumVars[match[1]] = true
		}
	}
	return ctx
}

// normalizeModuleStarts 返回排序去重后的模块起点。
func normalizeModuleStarts(starts []int) []int {
	if len(starts) == 0 {
		return nil
	}
	sorted := append([]int(nil), starts...)
	sort.Ints(sorted)
	unique := sorted[:1]
	for _, start := range sorted[1:] {
		if start != unique[len(unique)-1] {
			unique = append(unique, start)
		}
	}
	return unique
}

// buildCompactConsts 收集每个模块内的字符串常量与元组常量。
func buildCompactConsts(text string, starts []int) map[int]map[string]string {
	consts := make(map[int]map[string]string)
	addConst := func(moduleStart int, name, value string) {
		if consts[moduleStart] == nil {
			consts[moduleStart] = make(map[string]string)
		}
		if _, exists := consts[moduleStart][name]; !exists {
			consts[moduleStart][name] = value
		}
	}
	for index, moduleStart := range starts {
		moduleEnd := len(text)
		if index+1 < len(starts) {
			moduleEnd = starts[index+1]
		}
		body := text[moduleStart:moduleEnd]
		for _, match := range compactConstRe.FindAllStringSubmatch(body, -1) {
			addConst(moduleStart, match[1], match[2])
		}
		for _, match := range compactTupleConstRe.FindAllStringSubmatch(body, -1) {
			addConst(moduleStart, match[1], match[2])
		}
	}
	return consts
}

// resolvePackage 沿基类链解析消息类所属协议包。
func (ctx *compactContext) resolvePackage(className string, moduleStart int, seen map[string]bool) string {
	if className == "" || seen[className] {
		return ""
	}
	seen[className] = true

	class := ctx.classByModule[moduleStart][className]
	if class == nil {
		return ""
	}
	if class.pkgExpr != "" {
		if pkg := ctx.resolveStringExpr(moduleStart, class.pkgExpr); pkg != "" {
			return pkg
		}
	}
	base := class.base
	if index := strings.LastIndex(base, "."); index >= 0 {
		base = base[index+1:]
	}
	if base == className {
		return ""
	}
	return ctx.resolvePackage(base, moduleStart, seen)
}

// resolveStringExpr 把 $p 返回的字面量或常量标识符解析为字符串。
func (ctx *compactContext) resolveStringExpr(moduleStart int, expr string) string {
	expr = strings.TrimSpace(expr)
	if expr == "" {
		return ""
	}
	if expr[0] == '"' || expr[0] == '\'' {
		if value, ok := unquoteJSString(expr); ok {
			return value
		}
		return ""
	}
	if compactIdentRe.MatchString(expr) {
		return ctx.consts[moduleStart][expr]
	}
	return ""
}

// enclosingClass 查找包含指定位置的最近类定义。
func (ctx *compactContext) enclosingClass(pos int) *compactClassDef {
	index := sort.Search(len(ctx.classes), func(i int) bool { return ctx.classes[i].start > pos }) - 1
	if index >= 0 && ctx.classes[index].end > pos {
		return ctx.classes[index]
	}
	return nil
}

// classifyDependency 判断 #N 依赖是消息还是枚举。
func (ctx *compactContext) classifyDependency(dependency string, moduleStart int) string {
	dependency = strings.TrimSpace(dependency)
	if !compactIdentRe.MatchString(dependency) {
		return "message"
	}
	if ctx.classByModule[moduleStart][dependency] != nil {
		return "message"
	}
	if ctx.enumVars[moduleStart][dependency] {
		return "enum"
	}
	if ctx.allClasses[dependency] {
		return "message"
	}
	if ctx.allEnumVars[dependency] {
		return "enum"
	}
	return "message"
}

// extractCompactMessages 从 static $() 紧凑描述符中提取消息。
func extractCompactMessages(text string, moduleStarts []int) []Message {
	ctx := newCompactContext(text, moduleStarts)

	var messages []Message
	for _, match := range compactDescriptorRe.FindAllStringIndex(text, -1) {
		arrayStart := match[1] - 1
		descriptor, deps, ok := parseCompactArray(text, arrayStart)
		if !ok {
			continue
		}

		shortName := descriptor
		if index := strings.IndexByte(descriptor, '|'); index >= 0 {
			shortName = descriptor[:index]
		}
		shortName = strings.TrimSpace(shortName)
		if shortName == "" {
			continue
		}

		pkg := ""
		moduleStart := 0
		varName := ""
		if class := ctx.enclosingClass(match[0]); class != nil {
			pkg = normalizePackagePrefix(ctx.resolvePackage(class.name, class.moduleStart, make(map[string]bool)))
			moduleStart = class.moduleStart
			varName = class.name
		}

		typeName := pkg + shortName
		pkgName, nestedName := parseTypeName(typeName)
		messages = append(messages, Message{
			TypeName:     typeName,
			VarName:      varName,
			InternalName: varName,
			Fields:       parseCompactFields(descriptor, deps, ctx, moduleStart),
			Package:      pkgName,
			ShortName:    nestedName,
			Pos:          match[0],
			ModuleStart:  moduleStart,
		})
	}
	return messages
}

// extractCompactEnums 从 QT 枚举调用中提取枚举声明。
func extractCompactEnums(text string, moduleStarts []int) []Enum {
	starts := normalizeModuleStarts(moduleStarts)
	consts := buildCompactConsts(text, starts)

	var enums []Enum
	for _, match := range compactEnumCallRe.FindAllStringSubmatchIndex(text, -1) {
		varName := text[match[2]:match[3]]
		pkg := ""
		if match[4] >= 0 {
			pkg = text[match[4]:match[5]]
		} else if match[6] >= 0 {
			moduleStart := moduleStartForPos(starts, match[0])
			pkg = consts[moduleStart][text[match[6]:match[7]]]
		}
		enumName := text[match[8]:match[9]]
		valuesStart := match[1] - 1
		valuesEnd := findMatchingBracket(text, valuesStart)

		typeName := normalizePackagePrefix(pkg) + enumName
		pkgName, shortName := parseTypeName(typeName)
		enums = append(enums, Enum{
			TypeName:    typeName,
			VarName:     varName,
			Values:      extractCompactEnumValues(text, valuesStart, shortName, valuesEnd),
			Package:     pkgName,
			ShortName:   shortName,
			Pos:         match[0],
			ModuleStart: moduleStartForPos(starts, match[0]),
		})
	}
	return enums
}

// parseCompactFields 解析描述符中 | 分隔的字段列表。
func parseCompactFields(descriptor string, deps []string, ctx *compactContext, moduleStart int) []Field {
	segments := strings.Split(descriptor, "|")
	fields := make([]Field, 0, len(segments)-1)
	for _, segment := range segments[1:] {
		field, err := parseCompactField(segment, deps, ctx, moduleStart)
		if err != nil {
			activeDiagnostics.addSkippedField(segment, err)
			continue
		}
		activeDiagnostics.addParsedField()
		fields = append(fields, *field)
	}
	return fields
}

// parseCompactField 解析单个 no name type[modifier][=jsonName] 字段。
func parseCompactField(segment string, deps []string, ctx *compactContext, moduleStart int) (*Field, error) {
	tokens := strings.Fields(segment)
	if len(tokens) >= 3 && strings.HasPrefix(tokens[len(tokens)-1], "=") {
		tokens = tokens[:len(tokens)-1]
	}
	if len(tokens) < 3 {
		return nil, fmt.Errorf("compact field needs no/name/type: %q", strings.TrimSpace(segment))
	}

	no, ok := parseJSInteger(tokens[0])
	if !ok {
		return nil, fmt.Errorf("invalid compact field number %q", tokens[0])
	}
	name := tokens[1]
	if !fieldNameRe.MatchString(name) {
		return nil, fmt.Errorf("invalid compact field name %q", name)
	}

	typeToken := tokens[2]
	modifier := ""
	if len(tokens) > 3 {
		modifier = tokens[3]
	}
	if last := typeToken[len(typeToken)-1]; last == '?' || last == '*' {
		modifier = string(last)
		typeToken = typeToken[:len(typeToken)-1]
	}

	field := &Field{No: no, Name: name}
	if comma := strings.IndexByte(typeToken, ','); comma >= 0 {
		key, keyOK := parseJSInteger(typeToken[:comma])
		if !keyOK {
			return nil, fmt.Errorf("invalid compact map key type %q", typeToken[:comma])
		}
		valueKind, valueType, err := resolveCompactType(typeToken[comma+1:], deps, ctx, moduleStart)
		if err != nil {
			return nil, err
		}
		field.Kind = "map"
		field.MapKey = key
		field.MapValueKind = valueKind
		field.MapValueT = valueType
	} else {
		kind, typ, err := resolveCompactType(typeToken, deps, ctx, moduleStart)
		if err != nil {
			return nil, err
		}
		field.Kind = kind
		field.T = typ
	}

	switch modifier {
	case "":
	case "?":
		field.Opt = true
	case "*":
		field.Repeated = true
	default:
		if !oneofNameRe.MatchString(modifier) {
			return nil, fmt.Errorf("invalid compact field modifier %q", modifier)
		}
		field.Oneof = modifier
	}
	return field, nil
}

// resolveCompactType 把标量编号或 #N 依赖解析为字段类型。
func resolveCompactType(token string, deps []string, ctx *compactContext, moduleStart int) (string, any, error) {
	token = strings.TrimSpace(token)
	if token == "" {
		return "", nil, errors.New("empty compact type")
	}
	if strings.HasPrefix(token, "#") {
		index, ok := parseJSInteger(token[1:])
		if !ok || index < 0 || index >= len(deps) {
			return "", nil, fmt.Errorf("invalid compact dependency reference %q", token)
		}
		dependency := strings.TrimSpace(deps[index])
		if dependency == "" {
			return "", nil, fmt.Errorf("empty compact dependency for %q", token)
		}
		return ctx.classifyDependency(dependency, moduleStart), dependency, nil
	}
	scalar, ok := parseJSInteger(token)
	if !ok {
		return "", nil, fmt.Errorf("invalid compact scalar type %q", token)
	}
	return "scalar", scalar, nil
}

// parseCompactArray 读取描述符数组，返回首字符串和后续依赖表达式。
func parseCompactArray(text string, start int) (string, []string, bool) {
	end := findMatchingBracket(text, start)
	if end < 0 {
		return "", nil, false
	}
	elements := splitTopLevelElements(text[start+1 : end])
	if len(elements) == 0 {
		return "", nil, false
	}
	descriptor, ok := unquoteJSString(elements[0])
	if !ok {
		return "", nil, false
	}
	deps := make([]string, 0, len(elements)-1)
	for _, element := range elements[1:] {
		deps = append(deps, strings.TrimSpace(element))
	}
	return descriptor, deps, true
}

// extractCompactEnumValues 读取 [[no,"NAME"],...] 形式的枚举值。
// QT 的第 5 个参数为 1 时，运行时会用枚举末段名称的 SCREAMING_SNAKE 形式作为值前缀，
// 例如 AgentHostAccountUsageSummary.Kind 的 UNSPECIFIED 变为 KIND_UNSPECIFIED。
func extractCompactEnumValues(text string, start int, enumName string, limit int) []EnumValue {
	end := findMatchingBracket(text, start)
	if end < 0 {
		return nil
	}
	if limit > 0 && limit < end {
		end = limit
	}
	var values []EnumValue
	for _, match := range compactEnumPairRe.FindAllStringSubmatch(text[start:end+1], -1) {
		no, ok := parseJSInteger(match[1])
		if !ok {
			continue
		}
		values = append(values, EnumValue{No: no, Name: match[2]})
	}
	tailEnd := end + 6
	if tailEnd > len(text) {
		tailEnd = len(text)
	}
	if compactEnumPrefixedRe.MatchString(text[end:tailEnd]) {
		prefix := screamingSnakePrefix(enumName)
		if prefix != "" {
			for i := range values {
				if !strings.HasPrefix(values[i].Name, prefix+"_") {
					values[i].Name = prefix + "_" + values[i].Name
				}
			}
		}
	}
	return values
}

// compactEnumPrefixedRe 匹配 QT 调用值数组尾部的 nameStyle=1 参数。
var compactEnumPrefixedRe = regexp.MustCompile(`\],\s*1[)\];,]`)

// screamingSnakePrefix 把枚举末段名称转成 SCREAMING_SNAKE 前缀。
// 与运行时一致：首字符与大写字母前插入下划线后整体大写，忽略末尾下划线。
func screamingSnakePrefix(enumName string) string {
	name := enumName
	if index := strings.LastIndexByte(name, '.'); index >= 0 {
		name = name[index+1:]
	}
	if name == "" {
		return ""
	}
	var builder strings.Builder
	for i, ch := range name {
		if i > 0 && ch >= 'A' && ch <= 'Z' {
			builder.WriteByte('_')
		}
		builder.WriteRune(ch)
	}
	return strings.ToUpper(builder.String())
}

// min 返回两个整数中的较小值。
func min(a, b int) int {
	if a < b {
		return a
	}
	return b
}

// findMatchingBracket 查找方括号块的配对结束位置，忽略字符串内容。
func findMatchingBracket(text string, start int) int {
	depth := 0
	var quote byte
	escaped := false
	for i := start; i < len(text); i++ {
		ch := text[i]
		if quote != 0 {
			if escaped {
				escaped = false
				continue
			}
			if ch == '\\' {
				escaped = true
				continue
			}
			if ch == quote {
				quote = 0
			}
			continue
		}
		switch ch {
		case '"', '\'', '`':
			quote = ch
		case '[':
			depth++
		case ']':
			depth--
			if depth == 0 {
				return i
			}
		}
	}
	return -1
}

// splitTopLevelElements 按顶层逗号拆分数组元素，保留嵌套结构。
func splitTopLevelElements(body string) []string {
	var elements []string
	depth := 0
	var quote byte
	escaped := false
	start := 0
	for i := 0; i < len(body); i++ {
		ch := body[i]
		if quote != 0 {
			if escaped {
				escaped = false
				continue
			}
			if ch == '\\' {
				escaped = true
				continue
			}
			if ch == quote {
				quote = 0
			}
			continue
		}
		switch ch {
		case '"', '\'', '`':
			quote = ch
		case '(', '[', '{':
			depth++
		case ')', ']', '}':
			depth--
		case ',':
			if depth == 0 {
				elements = append(elements, body[start:i])
				start = i + 1
			}
		}
	}
	elements = append(elements, body[start:])
	return elements
}

// unquoteJSString 去掉字符串字面量的引号并还原常见转义。
func unquoteJSString(raw string) (string, bool) {
	raw = strings.TrimSpace(raw)
	if len(raw) < 2 {
		return "", false
	}
	quote := raw[0]
	if quote != '"' && quote != '\'' {
		return "", false
	}
	if raw[len(raw)-1] != quote {
		return "", false
	}

	var builder strings.Builder
	escaped := false
	for i := 1; i < len(raw)-1; i++ {
		ch := raw[i]
		if escaped {
			switch ch {
			case 'n':
				builder.WriteByte('\n')
			case 't':
				builder.WriteByte('\t')
			case 'r':
				builder.WriteByte('\r')
			case '\\':
				builder.WriteByte('\\')
			case '"':
				builder.WriteByte('"')
			case '\'':
				builder.WriteByte('\'')
			default:
				builder.WriteByte(ch)
			}
			escaped = false
			continue
		}
		if ch == '\\' {
			escaped = true
			continue
		}
		builder.WriteByte(ch)
	}
	return builder.String(), true
}

// normalizePackagePrefix 保证协议包前缀以点结尾。
func normalizePackagePrefix(pkg string) string {
	pkg = strings.TrimSpace(pkg)
	if pkg == "" || strings.HasSuffix(pkg, ".") {
		return pkg
	}
	return pkg + "."
}
