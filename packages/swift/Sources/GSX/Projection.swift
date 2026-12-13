import GSXFFI

extension GSX {
    public enum MediaKind: String, Sendable, Hashable, Decodable {
        case image, video, gif, audio

        var native: UInt32 {
            switch self {
            case .image: UInt32(GSX_MEDIA_IMAGE)
            case .video: UInt32(GSX_MEDIA_VIDEO)
            case .gif: UInt32(GSX_MEDIA_GIF)
            case .audio: UInt32(GSX_MEDIA_AUDIO)
            }
        }
    }

    public enum Placement: String, Sendable, Hashable, Decodable {
        case post, reel, story

        var native: UInt32 {
            switch self {
            case .post: UInt32(GSX_PLACEMENT_POST)
            case .reel: UInt32(GSX_PLACEMENT_REEL)
            case .story: UInt32(GSX_PLACEMENT_STORY)
            }
        }
    }

    public enum Overflow: String, Sendable, Hashable, Decodable {
        case truncate, thread

        var native: UInt32 {
            switch self {
            case .truncate: UInt32(GSX_OVERFLOW_TRUNCATE)
            case .thread: UInt32(GSX_OVERFLOW_THREAD)
            }
        }
    }

    public struct MediaFact: Sendable, Hashable, Decodable {
        public enum Format: String, Sendable, Hashable, Decodable {
            case image, gif, video, audio

            var native: UInt32 {
                switch self {
                case .image: UInt32(GSX_FORMAT_IMAGE)
                case .gif: UInt32(GSX_FORMAT_GIF)
                case .video: UInt32(GSX_FORMAT_VIDEO)
                case .audio: UInt32(GSX_FORMAT_AUDIO)
                }
            }
        }

        public var id: String
        public var format: Format
        public var alt: String?
        public var spoiler: Bool
        public var inline: Bool

        public init(id: String, format: Format, alt: String? = nil, spoiler: Bool = false, inline: Bool = false) {
            self.id = id
            self.format = format
            self.alt = alt
            self.spoiler = spoiler
            self.inline = inline
        }

        private enum CodingKeys: String, CodingKey {
            case id, format, alt, spoiler, inline
        }

        public init(from decoder: any Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            try self.init(
                id: c.decode(String.self, forKey: .id),
                format: c.decode(Format.self, forKey: .format),
                alt: c.decodeIfPresent(String.self, forKey: .alt),
                spoiler: c.contains(.spoiler) ? c.decode(Bool.self, forKey: .spoiler) : false,
                inline: c.contains(.inline) ? c.decode(Bool.self, forKey: .inline) : false
            )
        }
    }

    public struct Facts: Sendable, Hashable, Decodable {
        public var media: MediaKind?
        public var mediaCount: Int
        public var placement: Placement?
        public var title: String?
        public var targetUrl: String?
        public var maxCharacters: UInt32?
        public var charactersReservedPerUrl: UInt32?
        public var captionLimit: UInt32?
        public var descriptionLimit: UInt32?
        public var hashtagLimit: UInt32?
        public var spoilerText: String?
        public var overflow: Overflow?
        public var entitiesAllowed: Bool
        public var items: [MediaFact]?

        public init(
            media: MediaKind? = nil,
            mediaCount: Int = 0,
            placement: Placement? = nil,
            title: String? = nil,
            targetUrl: String? = nil,
            maxCharacters: UInt32? = nil,
            charactersReservedPerUrl: UInt32? = nil,
            captionLimit: UInt32? = nil,
            descriptionLimit: UInt32? = nil,
            hashtagLimit: UInt32? = nil,
            spoilerText: String? = nil,
            overflow: Overflow? = nil,
            entitiesAllowed: Bool = false,
            items: [MediaFact]? = nil
        ) {
            self.media = media
            self.mediaCount = mediaCount
            self.placement = placement
            self.title = title
            self.targetUrl = targetUrl
            self.maxCharacters = maxCharacters
            self.charactersReservedPerUrl = charactersReservedPerUrl
            self.captionLimit = captionLimit
            self.descriptionLimit = descriptionLimit
            self.hashtagLimit = hashtagLimit
            self.spoilerText = spoilerText
            self.overflow = overflow
            self.entitiesAllowed = entitiesAllowed
            self.items = items
        }

        private enum CodingKeys: String, CodingKey {
            case media, mediaCount, placement, title, targetUrl, maxCharacters, charactersReservedPerUrl, captionLimit
            case descriptionLimit, hashtagLimit, spoilerText, overflow, entitiesAllowed, items
        }

        public init(from decoder: any Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            media = try c.decodeIfPresent(MediaKind.self, forKey: .media)
            mediaCount = try c.decodeIfPresent(Int.self, forKey: .mediaCount) ?? 0
            placement = try c.decodeIfPresent(Placement.self, forKey: .placement)
            title = try c.decodeIfPresent(String.self, forKey: .title)
            targetUrl = try c.decodeIfPresent(String.self, forKey: .targetUrl)
            maxCharacters = try c.decodeIfPresent(UInt32.self, forKey: .maxCharacters)
            charactersReservedPerUrl = try c.decodeIfPresent(UInt32.self, forKey: .charactersReservedPerUrl)
            captionLimit = try c.decodeIfPresent(UInt32.self, forKey: .captionLimit)
            descriptionLimit = try c.decodeIfPresent(UInt32.self, forKey: .descriptionLimit)
            hashtagLimit = try c.decodeIfPresent(UInt32.self, forKey: .hashtagLimit)
            spoilerText = try c.decodeIfPresent(String.self, forKey: .spoilerText)
            overflow = try c.decodeIfPresent(Overflow.self, forKey: .overflow)
            entitiesAllowed = try c.decodeIfPresent(Bool.self, forKey: .entitiesAllowed) ?? false
            items = try c.decodeIfPresent([MediaFact].self, forKey: .items)
        }
    }

    public struct Projection: Sendable, Hashable, Decodable {
        public let fields: [Field]
        public let measurements: [Measurement]
        public let changes: [Change]
        public let diagnostics: [Diagnostic]
        public let media: [String]
        public let blocks: [Block]?
        public let items: [Attachment]?
        public let parts: [Part]?
    }

    public struct Part: Sendable, Hashable, Decodable {
        public let fields: [Field]
        public let measurements: [Measurement]
        public let media: [String]
        public let items: [Attachment]
        public let range: Range<Int>
        public let boundary: Boundary?
    }

    public enum Boundary: String, Sendable, Hashable, Decodable {
        case paragraph, sentence, word, grapheme
    }

    public struct Attachment: Sendable, Hashable, Decodable {
        public let reference: String
        public let alt: String?
        public let spoiler: Bool
    }

    public struct Item: Sendable, Hashable, Decodable {
        public let reference: String
        public let alt: String?
        public let spoiler: Bool
    }

    public enum Block: Sendable, Hashable, Decodable {
        case text(String)
        case media(items: [Item], layout: Layout?)
        case file(Item)
        case separator

        enum CodingKeys: String, CodingKey {
            case text, items, layout, file, separator
        }

        public init(from decoder: any Decoder) throws {
            let container = try decoder.container(keyedBy: CodingKeys.self)
            if let text = try container.decodeIfPresent(String.self, forKey: .text) {
                self = .text(text)
            } else if let file = try container.decodeIfPresent(Item.self, forKey: .file) {
                self = .file(file)
            } else if try container.decodeIfPresent(Bool.self, forKey: .separator) == true {
                self = .separator
            } else {
                self = .media(
                    items: try container.decode([Item].self, forKey: .items),
                    layout: try container.decodeIfPresent(Layout.self, forKey: .layout)
                )
            }
        }
    }

    public enum FieldName: String, Sendable, Hashable, Decodable {
        case text, title, description, alt
    }

    public struct Field: Sendable, Hashable, Decodable {
        public let name: FieldName
        public let text: String
        public let links: [Range<Int>]
        public let entities: [Entity]
    }

    public enum Style: String, Sendable, Hashable, Decodable {
        case bold, italic, underline, strikethrough, spoiler, code, link, tag, pre, blockquote, date, mention
    }

    public struct Entity: Sendable, Hashable, Decodable {
        public enum Format: String, Sendable, Hashable, Decodable {
            case t, T, d, D, dt, Dt, wDt, r
        }

        public let style: Style
        public let range: Range<Int>
        public let value: String?
        public let format: Format?
    }

    public enum Unit: String, Sendable, Hashable, Decodable {
        case graphemes
        case codePoints = "code-points"
        case utf16CodeUnits = "utf16-code-units"
        case utf8Bytes = "utf8-bytes"
        case xWeighted = "x-weighted"
        case mastodonWeighted = "mastodon-weighted"
        case threadsWeighted = "threads-weighted"
        case hashtags, mentions, links
    }

    public struct Measurement: Sendable, Hashable, Decodable {
        public let field: FieldName
        public let unit: Unit
        public let value: Int
        public let maximum: Int?
        public let block: Int?
        public let item: Int?
    }

    public enum ChangeClass: String, Sendable, Hashable, Decodable {
        case approximated
        case textualFallback = "textual_fallback"
        case unwrapped, omitted, blocked
    }

    public enum Feature: String, Sendable, Hashable, Decodable {
        case heading
        case thematicBreak = "thematic_break"
        case blockquote
        case bulletList = "bullet_list"
        case orderedList = "ordered_list"
        case compoundList = "compound_list"
        case codeBlock = "code_block"
        case table
        case taskList = "task_list"
        case media, emphasis, strong, strikethrough, underline, highlight, spoiler
        case inlineCode = "inline_code"
        case math
        case link
        case linkTitle = "link_title"
        case datetime
        case angleBrackets = "angle_brackets"
        case text, title
        case targetUrl = "target_url"
        case hashtag, mention
    }

    public struct Truncated: Sendable, Hashable, Decodable {
        public let unit: Unit
        public let maximum: Int
        public let value: Int
        public let exact: Bool
    }

    public struct Change: Sendable, Hashable, Decodable {
        public let kind: ChangeClass
        public let feature: Feature
        public let reason: String
        public let code: String?
        public let field: FieldName
        public let range: Range<Int>?
        public let truncated: Truncated?
        public let block: Int?
        public let item: Int?

        enum CodingKeys: String, CodingKey {
            case kind = "class", feature, reason, code, field, range, truncated, block, item
        }
    }

    public enum FactName: String, Sendable, Hashable, Decodable {
        case media, mediaCount, placement, title, targetUrl, maxCharacters, charactersReservedPerUrl
        case captionLimit, descriptionLimit, hashtagLimit, spoilerText, overflow, entitiesAllowed, items
    }

    public struct Target: Sendable, Hashable, Decodable {
        public enum Form: String, Sendable, Hashable, Decodable {
            case plain = "plain/1"
            case entities = "entities/1"
            case html = "html/1"
            case markdown = "markdown/1"
            case blocks = "blocks/1"
        }

        public enum Offsets: String, Sendable, Hashable, Decodable {
            case utf8, utf16
        }

        public let name: String
        public let form: Form
        public let offsets: Offsets?
        public let digest: String
        public let manifest: String
        public let codes: [String]
        public let threads: Bool
        public let facts: [FactName]
        public let fields: [TargetField]
        public let limits: [Limit]
        public let features: [Rule]
        public let media: MediaCapabilities
    }

    public struct TargetField: Sendable, Hashable, Decodable {
        public enum Media: String, Sendable, Hashable, Decodable {
            case any, image, video
        }

        public let name: FieldName
        public let required: Bool
        public let media: Media
    }

    public struct Limit: Sendable, Hashable, Decodable {
        public enum Media: String, Sendable, Hashable, Decodable {
            case any, with, without, image, video, gif, audio
        }

        public enum Rendering: String, Sendable, Hashable, Decodable {
            case payload, visible
        }

        public let field: FieldName
        public let unit: Unit
        public let maximum: Int?
        public let fact: FactName?
        public let placements: [Placement]?
        public let media: Media
        public let rendering: Rendering
    }

    public struct Rule: Sendable, Hashable, Decodable {
        public struct Condition: Sendable, Hashable, Decodable {
            public enum When: String, Sendable, Hashable, Decodable {
                case labelIsHref = "label_is_href"
                case labelInvisible = "label_invisible"
                case titleSource = "title_source"
                case empty, overflow, capped, nested, info, blocks, depth, columns, group, cut, inline, missing
                case duplicate, count, spoiler, truncated, refused, thread, code, post
                case blankLines = "blank_lines"
            }

            public let when: When
            public let kind: ChangeClass
            public let reason: String

            enum CodingKeys: String, CodingKey {
                case when, kind = "class", reason
            }
        }

        public let feature: Feature
        public let kind: ChangeClass
        public let reason: String
        public let conditions: [Condition]

        enum CodingKeys: String, CodingKey {
            case feature, kind = "class", reason, conditions
        }
    }

    public struct MediaCapabilities: Sendable, Hashable, Decodable {
        public enum SpoilerMode: String, Sendable, Hashable, Decodable {
            case carried, widened, omitted
        }

        public struct Spoiler: Sendable, Hashable, Decodable {
            public let mode: SpoilerMode
            public let formats: [MediaFact.Format]
        }

        public struct Group: Sendable, Hashable, Decodable {
            public let layout: Layout
            public let formats: [MediaFact.Format]
            public let minimum: Int
            public let maximum: Int
        }

        public let formats: [MediaFact.Format]
        public let alt: [MediaFact.Format]
        public let spoiler: Spoiler
        public let inline: Bool
        public let groups: [Group]
    }

    struct ProjectionWire: Decodable {
        let projection: Projection?
        let error: ParseError?
    }

    struct Listing: Decodable {
        let targets: [Target]
    }
}
