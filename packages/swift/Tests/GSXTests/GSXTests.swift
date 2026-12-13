import Foundation
import GSX
import Testing

@Test func parsesNodesWithUTF16Ranges() throws {
    let document = try GSX.parse("😀 **a**")
    let paragraph = try #require(document.children.first)
    #expect(paragraph.kind == .paragraph)
    #expect(paragraph.children.map(\.kind) == [.text(value: "😀 "), .strong])
    #expect(paragraph.children[1].range == 3..<8)
    #expect(document.markers.map(\.range) == [3..<5, 6..<8])
}

@Test func passesMedia() throws {
    let media = [GSX.Media(id: "v", cover: "c"), GSX.Media(id: "c")]
    let document = try GSX.parse("::media{id=\"v\"}", media: media)
    #expect(document.children.first?.kind == .mediaReference(id: "v"))
    let unknown = try GSX.parse("::media{id=\"x\"}", media: media)
    #expect(unknown.diagnostics.first?.code == .mediaReferenceUnknown)
}

@Test func throwsParseErrors() {
    #expect(throws: GSX.ParseError.self) { try GSX.parse("a\u{0}b") }
    do {
        _ = try GSX.parse("😀\u{1}")
    } catch let error as GSX.ParseError {
        #expect(error.range == 2..<3)
        #expect(error.details.codePoint == 1)
    } catch {
        Issue.record(error)
    }
    do {
        _ = try GSX.parse(String(repeating: ">", count: 65))
    } catch let error as GSX.ParseError {
        #expect(error.code == .markdownTooComplex)
        #expect(error.details.limit == .containerDepth)
        #expect(!error.description.isEmpty)
    } catch {
        Issue.record(error)
    }
}

@Test func projectsWithFacts() throws {
    let plain = try GSX.project("# Hi\n\n*a*", target: "x-plain")
    #expect(plain.fields.map(\.text) == ["Hi\n\na"])
    #expect(plain.changes.first?.kind == .textualFallback)
    #expect(plain.measurements.first?.unit == .xWeighted)

    let facts = GSX.Facts(media: .video, mediaCount: 1, title: "T")
    let video = try GSX.project("a\n\n::media{id=\"p1\"}", target: "youtube-plain", facts: facts, media: [GSX.Media(id: "p1")])
    #expect(video.fields.first { $0.name == .title }?.text == "T")
    #expect(video.media == ["p1"])

    let link = try GSX.project("**a** [b](https://c.example)", target: "bluesky-entities")
    let entity = try #require(link.fields.first?.entities.first)
    #expect(entity.style == .link && entity.range == 2..<3 && entity.value == "https://c.example/")
    #expect(try GSX.project("", target: "x-plain").changes.first?.code == "TEXT_EMPTY")

    #expect(throws: GSX.InternalError.self) { try GSX.projectJSON("a", target: "nope") }
    #expect(throws: GSX.ParseError.self) { try GSX.project("a\u{0}b", target: "x-plain") }
}

@Test func locatesThreadPartsInTheSource() throws {
    let paragraph = "Ёжик в тумане 👩🏽‍💻 идёт по лесу и считает шаги до самого конца тропинки, не торопясь."
    let markdown = Array(repeating: paragraph, count: 8).joined(separator: "\n\n")
    let projection = try GSX.project(markdown, target: "x-plain", facts: GSX.Facts(overflow: .thread))
    let parts = try #require(projection.parts)
    #expect(parts.count > 1)
    let units = Array(markdown.utf16)
    for part in parts {
        let source = String(decoding: units[part.range], as: UTF16.self)
        #expect(source == part.fields.first?.text)
    }
    #expect(parts.dropLast().allSatisfy { $0.boundary == .paragraph })
    #expect(parts.last?.boundary == nil)
}

@Test func decodesMissingMediaFlags() throws {
    let data = Data(#"{"items":[{"id":"a","format":"image"}]}"#.utf8)
    let facts = try JSONDecoder().decode(GSX.Facts.self, from: data)
    let item = try #require(facts.items?.first)
    #expect(item == GSX.MediaFact(id: "a", format: .image))

    let projection = try GSX.project("::media{id=\"a\"}", target: "discord-blocks", facts: facts, media: [GSX.Media(id: "a")])
    guard case .file(let file) = projection.blocks?.first else { Issue.record("expected a file block"); return }
    #expect(file.reference == "media:a" && !file.spoiler)
}

@Test func decodesExplicitMediaFlags() throws {
    let data = Data(#"""
        {"items":[
            {"id":"a","format":"image","spoiler":true,"alt":"A cat"},
            {"id":"b","format":"gif","inline":true,"alt":null},
            {"id":"c","format":"video","spoiler":true,"inline":true},
            {"id":"d","format":"audio","spoiler":false,"inline":false}
        ]}
        """#.utf8)
    let facts = try JSONDecoder().decode(GSX.Facts.self, from: data)
    #expect(facts.items == [
        GSX.MediaFact(id: "a", format: .image, alt: "A cat", spoiler: true),
        GSX.MediaFact(id: "b", format: .gif, inline: true),
        GSX.MediaFact(id: "c", format: .video, spoiler: true, inline: true),
        GSX.MediaFact(id: "d", format: .audio),
    ])
}

@Test(arguments: ["spoiler", "inline"], ["null", "1", #""true""#])
func rejectsInvalidMediaFlags(flag: String, value: String) throws {
    let data = Data(#"{"items":[{"id":"a","format":"image","\#(flag)":\#(value)}]}"#.utf8)
    let error = try #require(throws: DecodingError.self) { try JSONDecoder().decode(GSX.Facts.self, from: data) }
    guard case .typeMismatch(let type, let context) = error else { Issue.record(error); return }
    #expect(type is Bool.Type)
    #expect(context.codingPath.last?.stringValue == flag)
}

@Test(arguments: [(#"{"format":"image"}"#, "id"), (#"{"id":"a"}"#, "format")])
func requiresMediaIDAndFormat(json: String, missing: String) throws {
    let error = try #require(throws: DecodingError.self) { try JSONDecoder().decode(GSX.MediaFact.self, from: Data(json.utf8)) }
    guard case .keyNotFound(let key, _) = error else { Issue.record(error); return }
    #expect(key.stringValue == missing)
}

@Test func laysOutBlocksWithMediaFacts() throws {
    let gif = GSX.MediaFact(id: "p", format: .gif, alt: "A cat", spoiler: true, inline: true)
    let facts = GSX.Facts(media: .image, mediaCount: 1, items: [gif])
    let blocks = try GSX.project("a\n\n::media{id=\"p\"}", target: "discord-blocks", facts: facts, media: [GSX.Media(id: "p")])
    let laid = try #require(blocks.blocks)
    #expect(laid.first == .text("a"))
    guard case .media(let items, let layout) = laid.last else { Issue.record("no media block in \(laid)"); return }
    #expect(items.map(\.reference) == ["media:p"] && items.first?.spoiler == true && layout == nil)
    let audio = GSX.Facts(media: .audio, mediaCount: 1, items: [GSX.MediaFact(id: "s", format: .audio, inline: true)])
    let filed = try GSX.project("::media{id=\"s\"}", target: "discord-blocks", facts: audio, media: [GSX.Media(id: "s")])
    guard case .file(let file) = filed.blocks?.first else { Issue.record("no file block in \(String(describing: filed.blocks))"); return }
    #expect(file.reference == "media:s" && file.alt == nil)
    #expect(try GSX.project("a", target: "x-plain").blocks == nil)
    #expect(try GSX.targets.contains { $0.name == "discord-blocks" && $0.form == .blocks })
}

@Test func listsTargets() throws {
    let targets = try GSX.targets
    #expect(targets.contains { $0.name == "bluesky-entities" && $0.form == .entities && $0.offsets == .utf8 })
    #expect(targets.allSatisfy { $0.digest.count == 16 && !$0.manifest.isEmpty })
}

@Test func returnsTheWireJSON() throws {
    #expect(try GSX.parseJSON("a") == #"{"document":{"children":[{"type":"paragraph","range":[0,1],"gapBefore":0,"children":[{"type":"text","range":[0,1],"value":"a"}]}],"markers":[],"diagnostics":[]}}"#)
    #expect(!GSX.version.isEmpty)
}
