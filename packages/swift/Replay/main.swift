import Foundation
import GSX

struct Case: Decodable {
    let markdown: String
    let media: [GSX.Media]
    let target: String?
    let facts: GSX.Facts?
}

struct CaseHeader: Decodable {
    let mediaRule: Bool?
    let mediaId: String?
    let targets: Bool?
    let target: String?
}

func quoted(_ text: String) -> String {
    var out = "\""
    for scalar in text.unicodeScalars {
        switch scalar {
        case "\"": out += "\\\""
        case "\\": out += "\\\\"
        case "\n": out += "\\n"
        case "\r": out += "\\r"
        case "\t": out += "\\t"
        case "\u{08}": out += "\\b"
        case "\u{0C}": out += "\\f"
        case "\u{00}"..."\u{1F}": out += String(format: "\\u%04x", scalar.value)
        default: out.unicodeScalars.append(scalar)
        }
    }
    return out + "\""
}

typealias Object = [String: Any]

func wire(_ json: String, _ key: String) throws -> Object {
    let root = try JSONSerialization.jsonObject(with: Data(json.utf8))
    guard let object = (root as? Object)?[key] as? Object else { fatalError("missing \(key) in \(json)") }
    return object
}

func check<T: Equatable>(_ value: T?, _ raw: Any?, nullable: Bool = false, line: Int = #line) {
    if let value {
        if let expected = raw as? T, value == expected { return }
    } else if nullable ? raw is NSNull : raw == nil {
        return
    }
    fatalError("line \(line): decoded \(String(describing: value)), expected \(String(describing: raw))")
}

func pairs<T>(_ values: [T]?, _ raw: Any?, line: Int = #line) -> Zip2Sequence<[T], [Object]> {
    if values == nil && raw == nil { return zip([], []) }
    guard let values, let rows = raw as? [Object], values.count == rows.count else {
        fatalError("line \(line): decoded array differs from \(String(describing: raw))")
    }
    return zip(values, rows)
}

func bounds(_ range: Range<Int>) -> [Int] {
    [range.lowerBound, range.upperBound]
}

func checkNodes(_ nodes: [GSX.Node]?, _ raw: Any?) {
    for (node, row) in pairs(nodes, raw) {
        check(bounds(node.range), row["range"])
        check(node.gapBefore, row["gapBefore"])
        if case .datetime(_, _, let format) = node.kind {
            check("datetime", row["type"])
            check(format?.rawValue, row["format"], nullable: true)
        } else if row["type"] as? String == "datetime" {
            fatalError("lost datetime at \(node.range)")
        }
        checkNodes(node.children.isEmpty ? nil : node.children, row["children"])
    }
}

func checkDiagnostics(_ diagnostics: [GSX.Diagnostic], _ raw: Object) {
    for (diagnostic, row) in pairs(diagnostics, raw["diagnostics"]) {
        check(bounds(diagnostic.range), row["range"])
    }
}

func checkPost(_ fields: [GSX.Field], _ measurements: [GSX.Measurement], _ items: [GSX.Attachment]?, _ raw: Object) {
    for (field, row) in pairs(fields, raw["fields"]) {
        check(field.links.map(bounds), row["links"])
        for (entity, entry) in pairs(field.entities, row["entities"]) {
            check(bounds(entity.range), entry["range"])
            check(entity.value, entry["value"], nullable: true)
            check(entity.format?.rawValue, entry["format"])
        }
    }
    for (measurement, row) in pairs(measurements, raw["measurements"]) {
        check(measurement.block, row["block"])
        check(measurement.item, row["item"])
        check(measurement.maximum, row["maximum"], nullable: true)
    }
    for (item, row) in pairs(items, raw["items"]) {
        check(item.reference, row["reference"])
        check(item.alt, row["alt"], nullable: true)
    }
}

func checkProjection(_ projection: GSX.Projection, _ raw: Object) {
    checkDiagnostics(projection.diagnostics, raw)
    checkPost(projection.fields, projection.measurements, projection.items, raw)
    for (part, row) in pairs(projection.parts, raw["parts"]) {
        check(bounds(part.range), row["range"])
        check(part.boundary?.rawValue, row["boundary"], nullable: true)
        checkPost(part.fields, part.measurements, part.items, row)
    }
    for (change, row) in pairs(projection.changes, raw["changes"]) {
        check(change.field.rawValue, row["field"])
        check(change.code, row["code"], nullable: true)
        check(change.range.map(bounds), row["range"], nullable: true)
        check(change.block, row["block"])
        check(change.item, row["item"])
        if let cut = change.truncated {
            guard let truncated = row["truncated"] as? Object else { fatalError("unexpected truncation: \(cut)") }
            check(cut.unit.rawValue, truncated["unit"])
            check(cut.maximum, truncated["maximum"])
            check(cut.value, truncated["value"])
            check(cut.exact, truncated["exact"])
        } else if !(row["truncated"] is NSNull) {
            fatalError("lost truncation: \(row)")
        }
    }
}

func checkError(_ error: GSX.ParseError, _ json: String) throws {
    let raw = try wire(json, "error")
    check(error.code.rawValue, raw["code"])
    check(error.range.map(bounds), raw["range"], nullable: true)
    guard let details = raw["details"] as? Object else { fatalError("missing details in \(json)") }
    check(error.details.scheme?.rawValue, details["scheme"])
    check(error.details.id, details["id"])
    check(error.details.index, details["index"])
    check(error.details.limit?.rawValue, details["limit"])
    check(error.details.maximum, details["maximum"])
    check(error.details.codePoint, details["codePoint"])
}

func array<T>(_ items: [T], _ each: (T) -> String) -> String {
    "[" + items.map(each).joined(separator: ",") + "]"
}

func optional<T>(_ value: T?, _ each: (T) -> String) -> String {
    value.map(each) ?? "null"
}

func listing() throws -> String {
    func target(_ target: GSX.Target) -> String {
        let fields = array(target.fields) {
            #"{"name":\#(quoted($0.name.rawValue)),"required":\#($0.required),"media":\#(quoted($0.media.rawValue))}"#
        }
        let limits = array(target.limits) { limit in
            #"{"field":\#(quoted(limit.field.rawValue)),"unit":\#(quoted(limit.unit.rawValue)),"#
                + #""maximum":\#(optional(limit.maximum) { String($0) }),"fact":\#(optional(limit.fact) { quoted($0.rawValue) }),"#
                + #""placements":\#(optional(limit.placements) { array($0) { quoted($0.rawValue) } }),"#
                + #""media":\#(quoted(limit.media.rawValue)),"rendering":\#(quoted(limit.rendering.rawValue))}"#
        }
        let features = array(target.features) { rule in
            let conditions = array(rule.conditions) {
                #"{"when":\#(quoted($0.when.rawValue)),"class":\#(quoted($0.kind.rawValue)),"reason":\#(quoted($0.reason))}"#
            }
            return #"{"feature":\#(quoted(rule.feature.rawValue)),"class":\#(quoted(rule.kind.rawValue)),"#
                + #""reason":\#(quoted(rule.reason)),"conditions":\#(conditions)}"#
        }
        let media = target.media
        let formats = { (formats: [GSX.MediaFact.Format]) in array(formats) { quoted($0.rawValue) } }
        let groups = array(media.groups) {
            #"{"layout":\#(quoted($0.layout.rawValue)),"formats":\#(formats($0.formats)),"#
                + #""minimum":\#($0.minimum),"maximum":\#($0.maximum)}"#
        }
        return #"{"name":\#(quoted(target.name)),"form":\#(quoted(target.form.rawValue)),"#
            + #""offsets":\#(optional(target.offsets) { quoted($0.rawValue) }),"digest":\#(quoted(target.digest)),"#
            + #""manifest":\#(quoted(target.manifest)),"codes":\#(array(target.codes, quoted)),"#
            + #""threads":\#(target.threads),"facts":\#(array(target.facts) { quoted($0.rawValue) }),"fields":\#(fields),"#
            + #""limits":\#(limits),"features":\#(features),"#
            + #""media":{"formats":\#(formats(media.formats)),"alt":\#(formats(media.alt)),"#
            + #""spoiler":{"mode":\#(quoted(media.spoiler.mode.rawValue)),"formats":\#(formats(media.spoiler.formats))},"#
            + #""inline":\#(media.inline),"groups":\#(groups)}}"#
    }
    return #"{"targets":\#(array(try GSX.targets, target))}"#
}

let targets = try GSX.targets
guard let target = targets.first(where: { $0.name == "x-plain" }) else { fatalError("targets: \(targets)") }

guard let media = target.features.first(where: { $0.feature == .media }),
    let duplicate = media.conditions.first(where: { $0.when == .duplicate }), duplicate.kind == .omitted
else { fatalError("missing duplicate media warning") }
let item = GSX.MediaFact(id: "a", format: .image)
let repeated = try GSX.project("Trip", target: target.name, facts: GSX.Facts(items: [item, item]))
guard repeated.changes.contains(where: {
    $0.feature == media.feature && $0.kind == duplicate.kind && $0.reason == duplicate.reason
}) else { fatalError("duplicate media warning differs from the catalog") }

let decoder = JSONDecoder()
func condition(_ when: String) throws -> GSX.Rule.Condition {
    let data = Data(#"{"when":"\#(when)","class":"omitted","reason":"editor_local"}"#.utf8)
    return try decoder.decode(GSX.Rule.Condition.self, from: data)
}
guard try condition("duplicate").reason == "editor_local" else { fatalError("lost custom reason") }
do {
    _ = try condition("future_condition")
    fatalError("accepted unknown condition")
} catch DecodingError.dataCorrupted(let context) where context.codingPath.last?.stringValue == "when" {}

do {
    let items = [GSX.MediaFact(id: #"x"/><img src="media:evil"#, format: .image)]
    _ = try GSX.projectJSON("", target: "telegram-html-rich", facts: GSX.Facts(items: items))
    fatalError("projectJSON accepts an item ID outside the media ID rule")
} catch {
    guard error.message == "item 0 id is not a media ID" else { fatalError("item ID refusal: \(error)") }
}

let pattern = try NSRegularExpression(pattern: GSX.mediaIdPattern)

func mediaRule(_ record: CaseHeader) throws -> String {
    guard let id = record.mediaId else {
        let quoted = String(decoding: try JSONEncoder().encode(GSX.mediaIdPattern), as: UTF8.self)
        return #"{"mediaIdMaxBytes":\#(GSX.mediaIdMaximumBytes),"mediaGroupMin":\#(GSX.mediaGroupMinimumCount),"#
            + #""mediaGroupMax":\#(GSX.mediaGroupMaximumCount),"mediaIdPattern":\#(quoted)}"#
    }
    let whole = NSRange(id.startIndex..., in: id)
    let matched = pattern.firstMatch(in: id, range: whole)?.range == whole
    guard matched == GSX.isMediaId(id) else { fatalError("mediaIdPattern and isMediaId differ for \(id.debugDescription)") }
    return matched ? "true" : "false"
}

let arguments = CommandLine.arguments.dropFirst()
guard let out = arguments.first, arguments.count > 1 else {
    FileHandle.standardError.write(Data("usage: App <out.jsonl> <corpus.jsonl>...\n".utf8))
    exit(2)
}

func records(in file: String, _ consume: (Data) throws -> Void) throws {
    let input = try FileHandle(forReadingFrom: URL(fileURLWithPath: file))
    defer { try? input.close() }
    var record = Data()
    var header = true
    func finishRecord() throws {
        if header {
            header = false
        } else if !record.isEmpty {
            try autoreleasepool { try consume(record) }
        }
        record.removeAll(keepingCapacity: true)
    }
    while let chunk = try input.read(upToCount: 64 * 1024), !chunk.isEmpty {
        var bytes = chunk[...]
        while let newline = bytes.firstIndex(of: 0x0A) {
            record.append(bytes[..<newline])
            try finishRecord()
            bytes = bytes[bytes.index(after: newline)...]
        }
        record.append(bytes)
    }
    if !record.isEmpty { try finishRecord() }
}

let url = URL(fileURLWithPath: out)
try Data().write(to: url)
let output = try FileHandle(forWritingTo: url)
func emit(_ value: String) throws {
    try output.write(contentsOf: Data((value + "\n").utf8))
}

for file in arguments.dropFirst() {
    try records(in: file) { line in
        let header = try decoder.decode(CaseHeader.self, from: line)
        if header.targets == true {
            try emit(listing())
            return
        }
        if header.mediaRule != nil || header.mediaId != nil {
            try emit(mediaRule(header))
            return
        }
        guard let input = try? decoder.decode(Case.self, from: line) else {
            try emit("-")
            if header.target == nil { try emit("-") }
            return
        }
        let media = input.media
        let facts = input.facts ?? GSX.Facts()
        let json: String
        do {
            json = try input.target.map { try GSX.projectJSON(input.markdown, target: $0, facts: facts, media: media) }
                ?? GSX.parseJSON(input.markdown, media: media)
        } catch let error as GSX.InternalError where input.target != nil {
            try emit(#"{"refused":"\#(error.message)"}"#)
            return
        }
        do {
            if let target = input.target {
                let projection = try GSX.project(input.markdown, target: target, facts: facts, media: media)
                try checkProjection(projection, wire(json, "projection"))
                guard projection.diagnostics == (try GSX.parse(input.markdown, media: media)).diagnostics else {
                    fatalError("project diagnostics differ from parse for \(json)")
                }
            } else {
                let document = try GSX.parse(input.markdown, media: media)
                let raw = try wire(json, "document")
                checkDiagnostics(document.diagnostics, raw)
                checkNodes(document.children, raw["children"])
                for (marker, row) in pairs(document.markers, raw["markers"]) {
                    check(bounds(marker.range), row["range"])
                }
            }
        } catch let error as GSX.ParseError {
            try checkError(error, json)
        }
        try emit(json)
        if input.target == nil {
            let serialized = try GSX.serializeJSON(input.markdown, media: media)
            do {
                let typed = try GSX.serialize(input.markdown, media: media)
                guard serialized.hasPrefix(#"{"serialized":"#) else { fatalError("serialize returned for \(serialized)") }
                let wire = try JSONDecoder().decode([String: String].self, from: Data(serialized.utf8))
                guard wire["serialized"] == typed else { fatalError("serialize differs for \(serialized)") }
            } catch let error as GSX.ParseError {
                try checkError(error, serialized)
            }
            try emit(serialized)
        }
    }
}
try output.close()
