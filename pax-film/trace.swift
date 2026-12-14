// Rebuild one set of fixed text outlines for masks, materials or deformation.
// Run from the checkout root. See the film README for the required typefaces.
import AppKit
import CoreText

func commands(_ geometry: CGPath) -> String {
    var commands = [String]()
    geometry.applyWithBlock { ptr in
        let element = ptr.pointee
        let op = Int(element.type.rawValue)
        let args = (0..<[1, 1, 2, 3, 0][op]).map { i in
            String(format: "%.2f,%.2f", element.points[i].x, element.points[i].y)
        }
        commands.append(["M", "L", "Q", "C", "Z"][op] + args.joined(separator: " "))
    }
    return commands.joined()
}

func trace(_ text: String, _ name: String, _ center: CGPoint, _ width: CGFloat, _ spacing: CGFloat = 0) {
    let font = CTFontCreateWithName(name as CFString, 100, nil)
    precondition(CTFontCopyPostScriptName(font) as String == name, "Activate \(name) before tracing")
    let line = CTLineCreateWithAttributedString(NSAttributedString(
        string: text, attributes: [.font: font, .kern: spacing]))
    let outline = CGMutablePath()
    for run in CTLineGetGlyphRuns(line) as! [CTRun] {
        let face = (CTRunGetAttributes(run) as NSDictionary)[kCTFontAttributeName] as! CTFont
        let count = CTRunGetGlyphCount(run)
        var ids = Array(repeating: CGGlyph(), count: count)
        var origins = Array(repeating: CGPoint.zero, count: count)
        CTRunGetGlyphs(run, CFRange(), &ids)
        CTRunGetPositions(run, CFRange(), &origins)
        for (id, p) in zip(ids, origins) {
            precondition(id != 0)
            guard let glyph = CTFontCreatePathForGlyph(face, id, nil) else { continue }
            outline.addPath(glyph, transform: CGAffineTransform(translationX: p.x, y: p.y))
        }
    }
    let ink = outline.boundingBoxOfPath
    let scale = width / ink.width
    var transform = CGAffineTransform(translationX: center.x, y: center.y)
        .scaledBy(x: scale, y: -scale).translatedBy(x: -ink.midX, y: -ink.midY)
    print(commands(outline.copy(using: &transform)!))
}

func animations() {
    guard let font = NSFont(name: "RealHeadPro-Bold", size: 332) else {
        fatalError("Activate RealHeadPro-Bold before tracing")
    }
    let text = "animations"
    let line = CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: [.font: font]))
    let run = (CTLineGetGlyphRuns(line) as! [CTRun])[0]
    precondition(CTRunGetGlyphCount(run) == text.count)
    var ids = [CGGlyph](repeating: 0, count: text.count)
    var origins = [CGPoint](repeating: .zero, count: text.count)
    CTRunGetGlyphs(run, CFRange(), &ids)
    CTRunGetPositions(run, CFRange(), &origins)
    let start = 960 - CTLineGetTypographicBounds(line, nil, nil, nil) / 2
    for (index, (glyph, origin)) in zip(ids, origins).enumerated() {
        var matrix = CGAffineTransform(translationX: start + origin.x, y: 701).scaledBy(x: 1, y: -1)
        let path = CTFontCreatePathForGlyph(font, glyph, &matrix)!
        var data = commands(path)
        // The last contour is the stem on the two i glyphs. Pax supplies moving dots.
        if index == 2 || index == 6 {
            data = String(data[data.lastIndex(of: "M")!...])
        }
        print(data)
    }
}

switch CommandLine.arguments.dropFirst().first {
case "art":
    let mono = URL(fileURLWithPath: "pax-std/assets/pax-example-host-fonts/JetBrainsMono.ttf")
    precondition(CTFontManagerRegisterFontsForURL(mono as CFURL, .process, nil))

    // Work in the calligrapher's 1672 x 940 space. Set each line on a flat baseline
    // before placing the visible ink bounds in the gaps between pen strokes.
    trace("LET", "RealHeadPro-Regular", CGPoint(x: 836, y: 128), 184, 50)
    trace("software", "JetBrainsMono-Regular", CGPoint(x: 836, y: 236), 860, 4)
    trace("BE", "RealHeadPro-Regular", CGPoint(x: 836, y: 348), 98, 43)
    trace("こだわり", "HiraMinProN-W6", CGPoint(x: 266, y: 350), 178)
    trace("ποίησις", "TimesNewRomanPS-ItalicMT", CGPoint(x: 1254, y: 137), 169)
    trace("लीला", "DevanagariMT", CGPoint(x: 373, y: 717), 122)
    trace("L’imagination au pouvoir !", "Baskerville-Italic", CGPoint(x: 1180, y: 767), 514)
case "studio":
    let center = CGPoint(x: 960, y: 180)
    trace("shaders,", "RealHeadPro-Bold", center, 1170, -0.7)
    trace("materials", "RealHeadPro-Bold", center, 1390, -0.7)
    trace("& lights", "RealHeadPro-Bold", center, 1130, -0.7)
    // The first a from materials is carried into animations at the same scale.
    trace("a", "RealHeadPro-Bold", CGPoint(x: 100, y: 100), 165.79)
case "kinetic":
    animations()
default:
    fatalError("Choose art, studio or kinetic")
}
