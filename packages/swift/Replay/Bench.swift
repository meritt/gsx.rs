import CryptoKit
import Darwin
import Foundation
import GSX

struct Workload: Decodable {
    let id: String
    let operation: String
    let markdown: String
    let target: String?
    let facts: GSX.Facts?
    let media: [GSX.Media]

    func raw() throws -> String {
        switch operation {
        case "parse": try GSX.parseJSON(markdown, media: media)
        case "serialize": try GSX.serializeJSON(markdown, media: media)
        default: try GSX.projectJSON(markdown, target: target!, facts: facts!, media: media)
        }
    }

    func typed() throws -> Any {
        switch operation {
        case "parse": try GSX.parse(markdown, media: media)
        case "serialize": try GSX.serialize(markdown, media: media)
        default: try GSX.project(markdown, target: target!, facts: facts!, media: media)
        }
    }

    func decode(_ value: String) throws -> Any {
        struct Parse: Decodable { let document: GSX.Document?; let error: GSX.ParseError? }
        struct Serialize: Decodable { let serialized: String?; let error: GSX.ParseError? }
        struct Project: Decodable { let projection: GSX.Projection?; let error: GSX.ParseError? }
        let data = Data(value.utf8)
        let decoder = JSONDecoder()
        switch operation {
        case "parse": return try decoder.decode(Parse.self, from: data)
        case "serialize": return try decoder.decode(Serialize.self, from: data)
        default: return try decoder.decode(Project.self, from: data)
        }
    }
}

struct Selection: Decodable {
    let markdown: String
    let target: String
    let media: [GSX.Media]
    let alt: String

    func call(_ items: [GSX.MediaFact]?, target: String? = nil) throws -> String {
        try GSX.projectJSON(markdown, target: target ?? self.target, facts: .init(items: items), media: media)
    }

    func items(_ count: Int) -> [GSX.MediaFact] {
        (0..<count).map { GSX.MediaFact(id: String(format: "m%04d", $0), format: .image, alt: alt) }
    }

    func operation(_ count: Int) -> () throws -> String {
        let values = items(count)
        return {
            do {
                let output = try call(values)
                precondition(count == 1024, "expected item-count refusal")
                return output
            } catch let error as GSX.InternalError {
                precondition(count == 1025 && error.message == "items has \(count) entries, over 1024", error.message)
                return error.message
            }
        }
    }

    func contract() throws -> [String: Any] {
        var checks: [String: Any] = try ["absent": identity(call(nil)), "empty": identity(call([]))]
        let oversize = items(1024) + [.init(id: "bad id", format: .image)]
        for name in [target, "unknown"] {
            do {
                _ = try call(oversize, target: name)
                preconditionFailure("expected refusal")
            } catch let error as GSX.InternalError {
                checks["badId:\(name)"] = error.message
            }
        }
        return checks
    }
}

struct Inputs: Decodable {
    let rows: [Workload]
    let retention: [Workload]
    let selection: Selection
}

@inline(never)
func consume<T>(_ value: T) {
    withExtendedLifetime(value) {}
}

func identity(_ text: String) -> [String: Any] {
    let bytes = Data(text.utf8)
    return ["bytes": bytes.count, "sha256": SHA256.hash(data: bytes).map { String(format: "%02x", $0) }.joined()]
}

func nanos() -> UInt64 { DispatchTime.now().uptimeNanoseconds }

func sample(heavy: Bool = false, _ call: () throws -> Void) rethrows -> [[String: Any]] {
    let start = nanos()
    var warmup = 0
    while nanos() - start < (heavy ? 500 : 200) * 1_000_000 {
        try call()
        warmup += 1
    }
    let warmupNs = nanos() - start
    let samples = try (0..<(heavy ? 50 : 128)).map { _ in
        let start = nanos()
        try call()
        return nanos() - start
    }
    return [["warmupCalls": warmup, "warmupNs": warmupNs, "samplesNs": samples]]
}

func checkpoint() -> [String: Any] {
    var task = mach_task_basic_info_data_t()
    var count = mach_msg_type_number_t(MemoryLayout.size(ofValue: task) / MemoryLayout<integer_t>.size)
    let status = withUnsafeMutablePointer(to: &task) { pointer in
        pointer.withMemoryRebound(to: integer_t.self, capacity: Int(count)) {
            task_info(mach_task_self_, task_flavor_t(MACH_TASK_BASIC_INFO), $0, &count)
        }
    }
    precondition(status == KERN_SUCCESS)
    var usage = rusage()
    precondition(getrusage(RUSAGE_SELF, &usage) == 0)
    var heap = malloc_statistics_t()
    malloc_zone_statistics(nil, &heap)
    return ["rssBytes": task.resident_size, "maxRssBytes": usage.ru_maxrss,
            "mallocInUseBytes": heap.size_in_use, "mallocInUseBlocks": heap.blocks_in_use,
            "mallocArenaBytes": heap.size_allocated]
}

func memory(_ inputs: Inputs, _ mode: String) throws -> [String: Any] {
    let typed = mode.hasSuffix("-typed")
    let calls: [() throws -> Any] = inputs.retention.map { row in
        { if typed { try row.typed() } else { try row.raw() } }
    }
    let source = inputs.retention[0].markdown
    let before = checkpoint()
    let afterLarge = try withExtendedLifetime(calls[0]()) { checkpoint() }
    let afterLargeDrop = checkpoint()
    for _ in 0..<64 { consume(try calls[1]()) }
    return ["before": before, "afterLarge": afterLarge, "afterLargeDrop": afterLargeDrop,
            "afterSmallDrops": checkpoint(), "sourceUtf8Bytes": source.utf8.count,
            "sourceIsContiguousUTF8": source.isContiguousUTF8]
}

func allocations(_ inputs: Inputs, _ mode: String) throws -> [String: Any] {
    guard let process = dlopen(nil, RTLD_NOW),
          let beginSymbol = dlsym(process, "gsx_profile_allocations_begin"),
          let readSymbol = dlsym(process, "gsx_profile_allocations_read") else {
        preconditionFailure("allocation interposer is required for item probes")
    }
    let begin = unsafeBitCast(beginSymbol, to: (@convention(c) () -> Void).self)
    let read = unsafeBitCast(readSymbol, to: (@convention(c) (UnsafeMutablePointer<UInt64>) -> Void).self)
    let run = inputs.selection.operation(Int(mode.split(separator: "-")[1])!)
    var counts = [UInt64](repeating: 0, count: 2)
    let before = checkpoint()
    try counts.withUnsafeMutableBufferPointer { values in
        begin()
        consume(try run())
        read(values.baseAddress!)
    }
    precondition(counts[0] > 0 && counts[1] > 0, "no allocations observed")
    return ["before": before, "afterDrop": checkpoint(),
            "facade": ["allocationCalls": counts[0], "requestedBytes": counts[1]]]
}

func profile(_ inputs: Inputs) throws -> [String: Any] {
    let rows = try inputs.rows.map { row in
        let output = try row.raw()
        let heavy = row.id.hasPrefix("references")
        return [
            "id": row.id, "input": identity(row.markdown), "output": identity(output),
            "sourceIsContiguousUTF8": row.markdown.isContiguousUTF8,
            "inputConversion": sample {
                var text = row.markdown
                text.withUTF8 { consume($0.count) }
            },
            "raw": try sample(heavy: heavy) { consume(try row.raw()) },
            "typed": try sample(heavy: heavy) { consume(try row.typed()) },
            "decode": try sample(heavy: heavy) { consume(try row.decode(output)) }
        ] as [String: Any]
    }
    var selection: [String: Any] = [:]
    for count in [1024, 1025] {
        let run = inputs.selection.operation(count)
        selection["items-\(count)-array"] = ["samples": try sample { consume(try run()) }, "output": identity(try run())]
    }
    return ["rows": rows, "selection": selection, "contract": try inputs.selection.contract()]
}

let arguments = Array(CommandLine.arguments.dropFirst())
let inputs = try JSONDecoder().decode(Inputs.self, from: Data(contentsOf: URL(filePath: arguments[0])))
let report: [String: Any]
switch arguments.dropFirst().first {
case nil: report = try profile(inputs)
case let mode? where mode.hasPrefix("items-"): report = try allocations(inputs, mode)
case let mode?: report = try memory(inputs, mode)
}
let encoded = try JSONSerialization.data(withJSONObject: report, options: [.sortedKeys])
FileHandle.standardOutput.write(encoded)
