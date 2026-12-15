import Foundation
import SwiftUI
import Messages
import ImageIO
import UniformTypeIdentifiers
#if os(iOS)
import AVFoundation
import PhotosUI
#endif
#if os(iOS) || os(tvOS) || os(watchOS)
import UIKit
#elseif os(macOS)
import AppKit
#endif

private func affineTransform(from coeffs: [Float]) -> CGAffineTransform {
    guard coeffs.count >= 6 else {
        return .identity
    }
    return CGAffineTransform(
        a: CGFloat(coeffs[0]),
        b: CGFloat(coeffs[1]),
        c: CGFloat(coeffs[2]),
        d: CGFloat(coeffs[3]),
        tx: CGFloat(coeffs[4]),
        ty: CGFloat(coeffs[5])
    )
}

private func safeInverseTransform(_ transform: CGAffineTransform) -> CGAffineTransform {
    let determinant = (transform.a * transform.d) - (transform.b * transform.c)
    guard abs(determinant) > .ulpOfOne else {
        return .identity
    }
    return transform.inverted()
}

private func resolvedDimension(_ value: Float) -> CGFloat? {
    guard value >= 0 else {
        return nil
    }
    return CGFloat(value)
}

private func resolvedSize(_ element: NativePositionElement) -> CGSize {
    CGSize(width: max(0, CGFloat(element.size_x)), height: max(0, CGFloat(element.size_y)))
}

private func resolvedTextSize(_ element: TextElement) -> CGSize {
    CGSize(width: max(0, CGFloat(element.size_x)), height: max(0, CGFloat(element.size_y)))
}

private func photoPickerMimeType(for url: URL, fallback: String = "image/*") -> String {
    if let type = try? url.resourceValues(forKeys: [.contentTypeKey]).contentType,
       let mimeType = type.preferredMIMEType {
        return mimeType
    }
    if let type = UTType(filenameExtension: url.pathExtension),
       let mimeType = type.preferredMIMEType {
        return mimeType
    }
    return fallback
}

private func photoPickerImageSize(for url: URL) -> (UInt32?, UInt32?) {
    guard
        let source = CGImageSourceCreateWithURL(url as CFURL, nil),
        let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any]
    else {
        return (nil, nil)
    }

    let width = (properties[kCGImagePropertyPixelWidth] as? NSNumber)?.uint32Value
    let height = (properties[kCGImagePropertyPixelHeight] as? NSNumber)?.uint32Value
    return (width, height)
}

private func photoPickerByteSize(for url: URL) -> UInt64 {
    if let values = try? url.resourceValues(forKeys: [.fileSizeKey]),
       let fileSize = values.fileSize {
        return UInt64(max(0, fileSize))
    }
    if let attributes = try? FileManager.default.attributesOfItem(atPath: url.path),
       let size = attributes[.size] as? NSNumber {
        return size.uint64Value
    }
    return 0
}

private func nativeImageFilePath(from pathOrURL: String) -> String {
    if let url = URL(string: pathOrURL), url.isFileURL {
        return url.path
    }
    return pathOrURL
}

private func photoPickerTemporaryURL(fileName: String?, fallbackExtension: String) -> URL {
    let ext = fileName.map { ($0 as NSString).pathExtension }
    let selectedExtension = ext?.isEmpty == false ? ext! : fallbackExtension
    let resolvedExtension = selectedExtension.trimmingCharacters(in: CharacterSet(charactersIn: "."))
    let baseName = UUID().uuidString
    let filename = resolvedExtension.isEmpty ? baseName : "\(baseName).\(resolvedExtension)"
    return FileManager.default.temporaryDirectory
        .appendingPathComponent("pax-photo-picker", isDirectory: true)
        .appendingPathComponent(filename, isDirectory: false)
}

private func photoPickerPrepareTemporaryDirectory() {
    let directory = FileManager.default.temporaryDirectory.appendingPathComponent("pax-photo-picker", isDirectory: true)
    try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
}

private enum PhotoPickerAssetError: Error, Equatable {
    case sizeLimitExceeded
    case failed(String)

    var message: String {
        switch self {
        case .sizeLimitExceeded:
            return "size_limit_exceeded"
        case .failed(let message):
            return message
        }
    }
}

private func photoPickerAsset(
    id: PaxNodeId,
    requestId: UInt64,
    sourceURL: URL,
    sourceKind: String,
    index: Int,
    maxBytes: UInt64
) -> Result<PhotoPickerSelectedAsset, PhotoPickerAssetError> {
    let byteSize = photoPickerByteSize(for: sourceURL)
    if maxBytes > 0 && byteSize > maxBytes {
        return .failure(.sizeLimitExceeded)
    }
    photoPickerPrepareTemporaryDirectory()
    let tempURL = photoPickerTemporaryURL(
        fileName: sourceURL.lastPathComponent,
        fallbackExtension: sourceURL.pathExtension.isEmpty ? "jpg" : sourceURL.pathExtension
    )
    do {
        if FileManager.default.fileExists(atPath: tempURL.path) {
            try FileManager.default.removeItem(at: tempURL)
        }
        try FileManager.default.copyItem(at: sourceURL, to: tempURL)
    } catch {
        return .failure(.failed(error.localizedDescription))
    }
    let (width, height) = photoPickerImageSize(for: tempURL)
    return .success(PhotoPickerSelectedAsset(
        tempId: "\(id)-\(requestId)-\(index)-\(UUID().uuidString)",
        fileName: sourceURL.lastPathComponent.isEmpty ? nil : sourceURL.lastPathComponent,
        mimeType: photoPickerMimeType(for: tempURL),
        byteSize: photoPickerByteSize(for: tempURL),
        width: width,
        height: height,
        sourceKind: sourceKind,
        handle: tempURL.absoluteString
    ))
}

private struct NativePhotoPickerRequest {
    let dispatcher: NativeInterruptDispatcher
    let id: PaxNodeId
    let requestId: UInt64
    let source: String
    let allowMultiple: Bool
    let maxBytesPerPhoto: UInt64

    init(element: PhotoPickerElement, dispatcher: NativeInterruptDispatcher = .shared) {
        self.dispatcher = dispatcher
        self.id = element.id
        self.requestId = element.trigger
        self.source = element.source
        self.allowMultiple = element.allowMultiple
        self.maxBytesPerPhoto = element.maxBytesPerPhoto
    }
}

private func combineCGSize(_ size: CGSize, into hasher: inout Hasher) {
    hasher.combine(size.width.bitPattern)
    hasher.combine(size.height.bitPattern)
}

private func combineCGFloat(_ value: CGFloat, into hasher: inout Hasher) {
    hasher.combine(value.bitPattern)
}

private func combinePath(_ path: CGPath, into hasher: inout Hasher) {
    path.applyWithBlock { elementPointer in
        let element = elementPointer.pointee
        let pointCount: Int
        switch element.type {
        case .moveToPoint:
            hasher.combine(0)
            pointCount = 1
        case .addLineToPoint:
            hasher.combine(1)
            pointCount = 1
        case .addQuadCurveToPoint:
            hasher.combine(2)
            pointCount = 2
        case .addCurveToPoint:
            hasher.combine(3)
            pointCount = 3
        case .closeSubpath:
            hasher.combine(4)
            pointCount = 0
        @unknown default:
            hasher.combine(99)
            pointCount = 0
        }
        for index in 0..<pointCount {
            combineCGFloat(element.points[index].x, into: &hasher)
            combineCGFloat(element.points[index].y, into: &hasher)
        }
    }
}

private func clipPathSignature(_ paths: [CGPath], size: CGSize) -> Int {
    var hasher = Hasher()
    combineCGSize(size, into: &hasher)
    hasher.combine(paths.count)
    for path in paths {
        combinePath(path, into: &hasher)
    }
    return hasher.finalize()
}

private func transformedClipPaths(_ paths: [CGPath], by transform: CGAffineTransform,
                                  projection: PaxNativeProjection? = nil) -> [CGPath] {
    paths.map { path in
        if let projection { return projection.projectPath(path) ?? CGMutablePath() }
        var transform = transform
        return path.copy(using: &transform) ?? path
    }
}

private func combineDouble(_ value: Double, into hasher: inout Hasher) {
    hasher.combine(value.bitPattern)
}

private func combineFloat(_ value: Float, into hasher: inout Hasher) {
    hasher.combine(value.bitPattern)
}

private func combineColor(_ color: Color, into hasher: inout Hasher) {
    // This signature detects value changes; resolving a color through AppKit
    // and ColorSync here repeats rendering work for every unchanged leaf.
    hasher.combine(color)
}

private func combineLiquidGlass(_ glass: AppleLiquidGlassPatchMessage?, into hasher: inout Hasher) {
    guard let glass else {
        hasher.combine(0)
        return
    }
    hasher.combine(1)
    hasher.combine(glass.groupId)
    combineDouble(glass.spacing, into: &hasher)
    hasher.combine(glass.interactive)
    hasher.combine(glass.variant)
    if let tint = glass.tint {
        combineColor(tint, into: &hasher)
    } else {
        hasher.combine(0)
    }
}

private func combineFont(_ font: PaxFont, into hasher: inout Hasher) {
    hasher.combine(font.type)
}

private func combineTextStyle(_ style: TextStyle, into hasher: inout Hasher) {
    combineFont(style.font, into: &hasher)
    combineColor(style.fill, into: &hasher)
    hasher.combine(style.alignmentMultiline)
    hasher.combine(style.font_size.bitPattern)
    hasher.combine(style.underline)
}

private func textAlignment(from alignment: TextAlignment) -> TextAlignment {
    alignment
}

struct RasterizedMaskHolePayload {
    let cgPath: CGPath
    let clipCGPaths: [CGPath]
    let opacity: CGFloat
}

struct RasterizedNativeMaskPayload {
    let signature: UInt64
    let size: CGSize
    let holes: [RasterizedMaskHolePayload]
}

private enum NativeMaskDebug {
    static let enabled = ProcessInfo.processInfo.environment["PAX_DEBUG_NATIVE_MASKS"] == "1"

    static func log(_ message: @autoclosure () -> String) {
        guard enabled else {
            return
        }
        fputs("[pax-native-mask] \(message())\n", stderr)
    }
}

private func currentNativeMaskScale() -> CGFloat {
#if os(iOS) || os(tvOS) || os(watchOS)
    #if targetEnvironment(simulator)
    return 1.0
    #else
    return UIScreen.main.scale
    #endif
#elseif os(macOS)
    return NSScreen.main?.backingScaleFactor ?? 1.0
#endif
}

private func configureNativeTransformLayer(_ layer: CALayer) {
    layer.allowsEdgeAntialiasing = true
    layer.edgeAntialiasingMask = [
        .layerLeftEdge,
        .layerRightEdge,
        .layerTopEdge,
        .layerBottomEdge
    ]
    disableNativeLayerImplicitActions(layer)
}

private let disabledNativeLayerActions: [String: CAAction] = [
    "anchorPoint": NSNull(),
    "backgroundColor": NSNull(),
    "borderColor": NSNull(),
    "borderWidth": NSNull(),
    "bounds": NSNull(),
    "contents": NSNull(),
    "contentsGravity": NSNull(),
    "contentsScale": NSNull(),
    "cornerRadius": NSNull(),
    "frame": NSNull(),
    "foregroundColor": NSNull(),
    "hidden": NSNull(),
    "masksToBounds": NSNull(),
    "opacity": NSNull(),
    "path": NSNull(),
    "position": NSNull(),
    "sublayers": NSNull(),
    "transform": NSNull(),
]

private func disableNativeLayerImplicitActions(_ layer: CALayer?) {
    layer?.actions = disabledNativeLayerActions
}

private func performWithoutNativeLayerActions(_ body: () -> Void) {
    CATransaction.begin()
    CATransaction.setDisableActions(true)
#if os(iOS) || os(tvOS) || os(watchOS)
    UIView.performWithoutAnimation(body)
#else
    body()
#endif
    CATransaction.commit()
}

private struct RasterizedNativeMaskCacheKey: Hashable {
    let signature: UInt64
    let width: UInt64
    let height: UInt64
    let scale: UInt64
}

private enum RasterizedNativeMaskImageCache {
    static var images: [RasterizedNativeMaskCacheKey: CGImage] = [:]
    static var costs: [RasterizedNativeMaskCacheKey: Int] = [:]
    static var insertionOrder: [RasterizedNativeMaskCacheKey] = []
    static var totalCost = 0
    static let maxEntries = 64
    static let maxCostBytes = 24 * 1024 * 1024

    static func image(for key: RasterizedNativeMaskCacheKey) -> CGImage? {
        images[key]
    }

    static func store(_ image: CGImage, for key: RasterizedNativeMaskCacheKey) {
        let cost = image.bytesPerRow * image.height
        if images[key] == nil {
            insertionOrder.append(key)
        } else if let previousCost = costs[key] {
            totalCost -= previousCost
        }
        images[key] = image
        costs[key] = cost
        totalCost += cost
        evictIfNeeded()
    }

    static func evictIfNeeded() {
        while (insertionOrder.count > maxEntries || totalCost > maxCostBytes),
              let oldest = insertionOrder.first
        {
            insertionOrder.removeFirst()
            images.removeValue(forKey: oldest)
            if let cost = costs.removeValue(forKey: oldest) {
                totalCost -= cost
            }
        }
    }
}

private func rasterPayload(from mask: ResolvedNativeMask) -> RasterizedNativeMaskPayload {
    RasterizedNativeMaskPayload(
        signature: mask.signature,
        size: mask.size,
        holes: mask.holes.map { hole in
            RasterizedMaskHolePayload(
                cgPath: hole.cgPath,
                clipCGPaths: hole.clipCGPaths,
                opacity: CGFloat(hole.opacity)
            )
        }
    )
}

// Opt-in CPU timing, also available in local release builds. Keep this outside
// the raster loop so ordinary presentation does not read environment variables.
private let nativeMaskInstrumentationEnabled =
    ProcessInfo.processInfo.environment["PAX_NATIVE_MASK_INSTRUMENTATION"] == "1"

func rasterizedMaskImage(
    payload: RasterizedNativeMaskPayload,
    scale: CGFloat
) -> CGImage? {
    let rasterStart = nativeMaskInstrumentationEnabled ? CFAbsoluteTimeGetCurrent() : 0
    let pixelWidth = max(Int(ceil(payload.size.width * scale)), 1)
    let pixelHeight = max(Int(ceil(payload.size.height * scale)), 1)
    defer {
        if nativeMaskInstrumentationEnabled {
            let milliseconds = (CFAbsoluteTimeGetCurrent() - rasterStart) * 1_000
            print(String(format: "[PaxNativeMask] size=%dx%d paths=%d raster_ms=%.3f",
                pixelWidth, pixelHeight, payload.holes.count, milliseconds))
        }
    }
    // Native masks consume coverage only. An alpha-only bitmap avoids computing,
    // and storing three unused color channels on every animated frame.
    guard let context = CGContext(
        data: nil,
        width: pixelWidth,
        height: pixelHeight,
        bitsPerComponent: 8,
        bytesPerRow: pixelWidth,
        space: nil,
        bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.alphaOnly.rawValue)
    ) else {
        return nil
    }

    // Pax/native leaf geometry is expressed in a top-left, Y-down space.
    // Raw CoreGraphics bitmap contexts default to a bottom-left, Y-up space,
    // so normalize the context before rasterizing hole geometry into the mask.
    // Frame clip paths are expressed in Pax's top-left, Y-down coordinate space.
    context.scaleBy(x: scale, y: scale)
    context.translateBy(x: 0, y: payload.size.height)
    context.scaleBy(x: 1, y: -1)
    let bounds = CGRect(origin: .zero, size: payload.size)
    context.setBlendMode(.normal)
    context.setFillColor(gray: 1.0, alpha: 1.0)
    context.fill(bounds)

    for hole in payload.holes {
        context.saveGState()
        for clip in hole.clipCGPaths {
            context.addPath(clip)
            context.clip()
        }
        // CALayer.mask consumes alpha, not luminance. Remove coverage from the
        // opaque backdrop directly so partial-opacity vector punch-through
        // attenuates the native leaf instead of acting like a color-only tint.
        context.setBlendMode(.destinationOut)
        context.setFillColor(gray: 1.0, alpha: hole.opacity)
        context.addPath(hole.cgPath)
        context.fillPath()
        context.restoreGState()
    }

    return context.makeImage()
}

private func rasterizedPositiveClipMaskImage(
    paths: [CGPath],
    size: CGSize,
    scale: CGFloat
) -> CGImage? {
    guard size.width > 0, size.height > 0, !paths.isEmpty else {
        return nil
    }
    let pixelWidth = max(Int(ceil(size.width * scale)), 1)
    let pixelHeight = max(Int(ceil(size.height * scale)), 1)
    let bytesPerRow = pixelWidth * 4
    let bitmapInfo = CGImageAlphaInfo.premultipliedLast.rawValue
        | CGBitmapInfo.byteOrder32Big.rawValue

    guard let context = CGContext(
        data: nil,
        width: pixelWidth,
        height: pixelHeight,
        bitsPerComponent: 8,
        bytesPerRow: bytesPerRow,
        space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: bitmapInfo
    ) else {
        return nil
    }

    context.scaleBy(x: scale, y: scale)
    context.translateBy(x: 0, y: size.height)
    context.scaleBy(x: 1, y: -1)
    context.setFillColor(gray: 1.0, alpha: 1.0)
    for path in paths {
        context.addPath(path)
    }
    context.fillPath()

    return context.makeImage()
}

private func rasterizedMaskCacheKey(
    payload: RasterizedNativeMaskPayload,
    scale: CGFloat
) -> RasterizedNativeMaskCacheKey {
    RasterizedNativeMaskCacheKey(
        signature: payload.signature,
        width: UInt64(Double(payload.size.width).bitPattern),
        height: UInt64(Double(payload.size.height).bitPattern),
        scale: UInt64(Double(scale).bitPattern)
    )
}

private func cachedRasterizedMaskImage(
    payload: RasterizedNativeMaskPayload,
    scale: CGFloat
) -> CGImage? {
    let key = rasterizedMaskCacheKey(payload: payload, scale: scale)
    if let cached = RasterizedNativeMaskImageCache.image(for: key) {
        return cached
    }
    guard let image = rasterizedMaskImage(payload: payload, scale: scale) else {
        return nil
    }
    RasterizedNativeMaskImageCache.store(image, for: key)
    return image
}

#if os(macOS)
func compositedMaskedSnapshotImage(
    snapshot: CGImage,
    mask: CGImage,
    size: CGSize,
    scale: CGFloat
) -> CGImage? {
    let pixelWidth = max(Int(ceil(size.width * scale)), 1)
    let pixelHeight = max(Int(ceil(size.height * scale)), 1)
    let bytesPerRow = pixelWidth * 4
    let bitmapInfo = CGImageAlphaInfo.premultipliedLast.rawValue
        | CGBitmapInfo.byteOrder32Big.rawValue

    guard let context = CGContext(
        data: nil,
        width: pixelWidth,
        height: pixelHeight,
        bitsPerComponent: 8,
        bytesPerRow: bytesPerRow,
        space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: bitmapInfo
    ) else {
        return nil
    }

    let rect = CGRect(origin: .zero, size: CGSize(width: pixelWidth, height: pixelHeight))
    context.interpolationQuality = .high
    // Alpha-only raster output is a CGImage mask. Drawing it with destinationIn
    // leaves zero-coverage pixels untouched. Interpret the same bytes as gray
    // coverage for clipping instead, without allocating another pixel buffer.
    guard let provider = mask.dataProvider,
          let coverage = CGImage(width: mask.width, height: mask.height,
              bitsPerComponent: 8, bitsPerPixel: 8, bytesPerRow: mask.bytesPerRow,
              space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGBitmapInfo(rawValue: 0),
              provider: provider, decode: nil, shouldInterpolate: true, intent: .defaultIntent) else {
        return nil
    }
    context.clip(to: rect, mask: coverage)
    context.draw(snapshot, in: rect)
    return context.makeImage()
}
#endif

#if os(iOS) || os(tvOS) || os(watchOS)
private func platformColor(_ color: Color) -> UIColor {
    UIColor(color)
}

private func nativeFillColor(_ color: Color, liquidGlass: AppleLiquidGlassPatchMessage?) -> UIColor {
    liquidGlass == nil ? platformColor(color) : .clear
}

private func alignedTextLayerFrame(containerSize: CGSize, measuredTextSize: CGSize, alignment: Alignment, clip: Bool) -> CGRect {
    let width = max(containerSize.width, 1)
    let clampedTextHeight = max(measuredTextSize.height, 1)
    let y: CGFloat
    switch alignment.vertical {
    case .center:
        y = clip ? max((containerSize.height - clampedTextHeight) * 0.5, 0) : (containerSize.height - clampedTextHeight) * 0.5
    case .bottom:
        y = clip ? max(containerSize.height - clampedTextHeight, 0) : containerSize.height - clampedTextHeight
    default:
        y = 0
    }
    let height = clip ? min(clampedTextHeight, max(containerSize.height - y, 1)) : clampedTextHeight
    return CGRect(x: 0, y: y, width: width, height: height)
}

private func platformLayerTextAlignment(_ alignment: Alignment) -> CATextLayerAlignmentMode {
    switch alignment.horizontal {
    case .center:
        return .center
    case .trailing:
        return .right
    default:
        return .left
    }
}

private func platformHorizontalTextAlignment(_ alignment: Alignment) -> NSTextAlignment {
    switch alignment.horizontal {
    case .center:
        return .center
    case .trailing:
        return .right
    default:
        return .left
    }
}

private func platformTextAlignment(_ alignment: TextAlignment) -> NSTextAlignment {
    switch alignment {
    case .center:
        return .center
    case .trailing:
        return .right
    default:
        return .left
    }
}
#elseif os(macOS)
private func platformColor(_ color: Color) -> NSColor {
    NSColor(color)
}

private func nativeFillColor(_ color: Color, liquidGlass: AppleLiquidGlassPatchMessage?) -> NSColor {
    liquidGlass == nil ? platformColor(color) : .clear
}

private func alignedTextLayerFrame(containerSize: CGSize, measuredTextSize: CGSize, alignment: Alignment, clip: Bool) -> CGRect {
    let width = max(containerSize.width, 1)
    let clampedTextHeight = max(measuredTextSize.height, 1)
    let y: CGFloat
    switch alignment.vertical {
    case .center:
        y = clip ? max((containerSize.height - clampedTextHeight) * 0.5, 0) : (containerSize.height - clampedTextHeight) * 0.5
    case .bottom:
        y = clip ? max(containerSize.height - clampedTextHeight, 0) : containerSize.height - clampedTextHeight
    default:
        y = 0
    }
    let height = clip ? min(clampedTextHeight, max(containerSize.height - y, 1)) : clampedTextHeight
    return CGRect(x: 0, y: y, width: width, height: height)
}

private func platformTextAlignment(_ alignment: TextAlignment) -> NSTextAlignment {
    switch alignment {
    case .center:
        return .center
    case .trailing:
        return .right
    default:
        return .left
    }
}

private func platformHorizontalTextAlignment(_ alignment: Alignment) -> NSTextAlignment {
    switch alignment.horizontal {
    case .center:
        return .center
    case .trailing:
        return .right
    default:
        return .left
    }
}

private func platformLayerTextAlignment(_ alignment: Alignment) -> CATextLayerAlignmentMode {
    switch alignment.horizontal {
    case .center:
        return .center
    case .trailing:
        return .right
    default:
        return .left
    }
}
#endif

public final class NativeLayerCountTracker {
    public static var shared: NativeLayerCountTracker { PaxNativeHostState.shared.layerCount }
    public private(set) var layerCount: Int = 1

    fileprivate init() {}

    public func update(_ count: Int) {
        layerCount = max(count, 1)
    }

    public func reset() {
        layerCount = 1
    }
}

public final class NativeScrollerHostRegistry {
#if os(iOS) || os(tvOS) || os(watchOS)
    public typealias HostView = UIView
#elseif os(macOS)
    public typealias HostView = NSView
#endif

    public struct Hosts {
        public let canvasHost: HostView
        public let contentHost: HostView
        fileprivate let scrollUpdater: ((CGPoint) -> Void)?
    }

    public static var shared: NativeScrollerHostRegistry { PaxNativeHostState.shared.scrollers }
    private var hosts: [PaxNodeId: Hosts] = [:]
    private var canvasOpacityMultipliers: [PaxNodeId: Double] = [:]

    fileprivate init() {}

    public func register(
        id: PaxNodeId,
        canvasHost: HostView,
        contentHost: HostView,
        scrollUpdater: ((CGPoint) -> Void)? = nil
    ) {
        hosts[id] = Hosts(
            canvasHost: canvasHost,
            contentHost: contentHost,
            scrollUpdater: scrollUpdater
        )
    }

    public func unregister(id: PaxNodeId) {
        hosts.removeValue(forKey: id)
        canvasOpacityMultipliers.removeValue(forKey: id)
    }

    public func canvasHost(for id: PaxNodeId) -> HostView? {
        hosts[id]?.canvasHost
    }

    public func contentHost(for id: PaxNodeId) -> HostView? {
        hosts[id]?.contentHost
    }

    public func setCanvasOpacityMultiplier(id: PaxNodeId, multiplier: Double) {
        canvasOpacityMultipliers[id] = min(max(multiplier, 0.0), 1.0)
    }

    public func canvasOpacityMultiplier(for id: PaxNodeId) -> Double {
        canvasOpacityMultipliers[id] ?? 1.0
    }

    @discardableResult
    public func updateScrollPosition(id: PaxNodeId, position: CGPoint) -> Bool {
        guard let scrollUpdater = hosts[id]?.scrollUpdater else {
            return false
        }
        scrollUpdater(position)
        return true
    }

    public func reset() {
        hosts.removeAll()
        canvasOpacityMultipliers.removeAll()
    }
}

/// Native models, surface registries and input routes owned by one mounted cartridge.
public final class PaxNativeHostState {
    let meshFiles = MeshFileReads()
    public static let shared = PaxNativeHostState(dispatcher: .shared)
    public let dispatcher: NativeInterruptDispatcher
    public let textElements = TextElements()
    public let frameElements = FrameElements()
    public let scrollerElements = ScrollerElements()
    public let buttonElements = ButtonElements()
    public let photoPickerElements = PhotoPickerElements()
    public let checkboxElements = CheckboxElements()
    public let nativeImageElements = NativeImageElements()
    public let youtubeVideoElements = YoutubeVideoElements()
    public let dropdownElements = DropdownElements()
    public let radioListElements = RadioListElements()
    public let sliderElements = SliderElements()
    public let textboxElements = TextboxElements()
    public let eventBlockerElements = EventBlockerElements()
    public let glassSurfaceElements = GlassSurfaceElements()
    public let layerCount = NativeLayerCountTracker()
    public let scrollers = NativeScrollerHostRegistry()
    public let invalidation = NativeSceneInvalidation()
    var masks: [PaxNodeId: ResolvedNativeMask] = [:]
#if os(macOS)
    // The host installs a named child and returns its idempotent teardown.
    public var mountInlineSession: ((String, NSView) -> (() -> Void)?)?
    lazy var culling = NativeCullingState(invalidation: invalidation)
#endif

    public init(dispatcher: NativeInterruptDispatcher = NativeInterruptDispatcher()) {
        self.dispatcher = dispatcher
        FontRegistrationObserver.shared.scenes.add(invalidation)
    }

    public static func reset() { shared.clear() }

    public func clear() {
        meshFiles.clear()
        textElements.reset()
        frameElements.reset()
        scrollerElements.reset()
        buttonElements.reset()
        photoPickerElements.reset()
        checkboxElements.reset()
        nativeImageElements.reset()
        youtubeVideoElements.reset()
        dropdownElements.reset()
        radioListElements.reset()
        sliderElements.reset()
        textboxElements.reset()
        eventBlockerElements.reset()
        glassSurfaceElements.reset()
        layerCount.reset()
        scrollers.reset()
        masks.removeAll()
#if os(macOS)
        culling.reset()
#endif
        invalidation.invalidate()
    }
}

#if os(macOS)
// Residency is independent of models and lifecycle: a detached leaf continues
// receiving patches and keeps its native instance for the next warm window.
internal final class NativeCullingState {
    static var shared: NativeCullingState { PaxNativeHostState.shared.culling }
    private let invalidation: NativeSceneInvalidation
    private(set) var cold: Set<PaxNodeId> = []
    private(set) var accessibilityActive = false
    private var observations: [NSKeyValueObservation] = []

    init(invalidation: NativeSceneInvalidation) {
        self.invalidation = invalidation
        accessibilityActive = NSWorkspace.shared.isVoiceOverEnabled || NSWorkspace.shared.isSwitchControlEnabled
        observations = [
            NSWorkspace.shared.observe(\.isVoiceOverEnabled) { [weak self] _, _ in self?.refreshAccessibility() },
            NSWorkspace.shared.observe(\.isSwitchControlEnabled) { [weak self] _, _ in self?.refreshAccessibility() }
        ]
    }

    private func refreshAccessibility() {
        DispatchQueue.main.async { [weak self] in
            self?.setAccessibilityActive(NSWorkspace.shared.isVoiceOverEnabled || NSWorkspace.shared.isSwitchControlEnabled)
        }
    }

    func setAccessibilityActive(_ value: Bool) {
        guard accessibilityActive != value else { return }
        accessibilityActive = value
        invalidation.invalidate()
    }

    func apply(cull: [PaxNodeId], restore: [PaxNodeId]) {
        cold.formUnion(cull)
        cold.subtract(restore)
    }

    func reset() {
        cold.removeAll()
        accessibilityActive = NSWorkspace.shared.isVoiceOverEnabled || NSWorkspace.shared.isSwitchControlEnabled
    }
}
#endif

#if os(macOS)
/// Implemented by a mount's canvas and native scene containers.
public protocol PaxNativeInputOwner: AnyObject {
    var nativeState: PaxNativeHostState { get }
}

extension NSView {
    // A pass-through InlineFrame can have host-owned design handles above its guest.
    public var paxAllowsProjectThumbnail: Bool {
        var ancestor: NSView? = self
        while let view = ancestor {
            if view.isHidden || view.alphaValue <= 0 ||
                (view as? NativeRenderingLayer.PlatformContainerView)?.inputPassthrough == true {
                return false
            }
            ancestor = view.superview
        }
        return true
    }

    var paxDispatcher: NativeInterruptDispatcher {
        var ancestor: NSView? = self
        while let view = ancestor {
            if let owner = view as? PaxNativeInputOwner { return owner.nativeState.dispatcher }
            ancestor = view.superview
        }
        return .shared
    }
}
#endif

public struct NativeRenderingLayer: View {
    let nativeState: PaxNativeHostState
    @ObservedObject var nativeSceneInvalidation: NativeSceneInvalidation

    public init(state: PaxNativeHostState = .shared) {
        nativeState = state
        nativeSceneInvalidation = state.invalidation
    }

    var textElements: TextElements { nativeState.textElements }
    var frameElements: FrameElements { nativeState.frameElements }
    var scrollerElements: ScrollerElements { nativeState.scrollerElements }
    var buttonElements: ButtonElements { nativeState.buttonElements }
    var photoPickerElements: PhotoPickerElements { nativeState.photoPickerElements }
    var checkboxElements: CheckboxElements { nativeState.checkboxElements }
    var nativeImageElements: NativeImageElements { nativeState.nativeImageElements }
    var youtubeVideoElements: YoutubeVideoElements { nativeState.youtubeVideoElements }
    var dropdownElements: DropdownElements { nativeState.dropdownElements }
    var radioListElements: RadioListElements { nativeState.radioListElements }
    var sliderElements: SliderElements { nativeState.sliderElements }
    var textboxElements: TextboxElements { nativeState.textboxElements }
    var eventBlockerElements: EventBlockerElements { nativeState.eventBlockerElements }
    var glassSurfaceElements: GlassSurfaceElements { nativeState.glassSurfaceElements }

    enum NativeLeafKind {
        case text(TextElement)
        case glassSurface(GlassSurfaceElement)
        case button(ButtonElement)
        case photoPicker(PhotoPickerElement)
        case checkbox(CheckboxElement)
        case slider(SliderElement)
        case dropdown(DropdownElement)
        case radioList(RadioListElement)
        case textbox(TextboxElement)
        case nativeImage(NativeImageElement)
        case youtubeVideo(YoutubeVideoElement)
        case eventBlocker(EventBlockerElement)

        var contentKey: String {
            switch self {
            case .text(let element):
#if os(macOS)
                // Preserve the host across representation/configuration changes.
                return "text"
#else
                if element.editable {
                    return "text-editable"
                }
                // UIKit uses its static layer for unclipped, non-editable text so
                // native text-view clipping does not cut off overflowing glyphs.
                if element.selectable && element.clip {
                    return "text-selectable"
                }
                return "text-static"
#endif
            case .glassSurface:
                return "glass-surface"
            case .button:
                return "button"
            case .photoPicker:
                return "photo-picker"
            case .checkbox:
                return "checkbox"
            case .slider:
                return "slider"
            case .dropdown:
                return "dropdown"
            case .radioList:
                return "radio-list"
            case .textbox(let element):
                return element.isTextArea ? "textbox-area" : "textbox-field"
            case .nativeImage:
                return "native-image"
            case .youtubeVideo:
                return "youtube-video"
            case .eventBlocker:
                return "event-blocker"
            }
        }

        var liquidGlass: AppleLiquidGlassPatchMessage? {
            switch self {
            case .glassSurface(let element):
                return element.liquidGlass
            case .button(let element):
                return element.liquidGlass
            case .checkbox(let element):
                return element.liquidGlass
            case .slider(let element):
                return element.liquidGlass
            case .dropdown(let element):
                return element.liquidGlass
            case .radioList(let element):
                return element.liquidGlass
            case .textbox(let element):
                return element.liquidGlass
            default:
                return nil
            }
        }

        var wrapsLiquidGlass: Bool {
            switch self {
            case .button, .checkbox, .slider, .dropdown, .radioList, .textbox:
                return liquidGlass != nil
            default:
                return false
            }
        }

        var glassCornerRadius: CGFloat {
            switch self {
            case .glassSurface(let element):
                return CGFloat(element.borderRadius)
            case .button(let element):
                return CGFloat(element.borderRadius)
            case .checkbox(let element):
                return CGFloat(element.borderRadius)
            case .slider(let element):
                return CGFloat(element.borderRadius)
            case .dropdown(let element):
                return CGFloat(element.borderRadius)
            case .textbox(let element):
                return CGFloat(element.borderRadius)
            default:
                return 0
            }
        }

        func contentSignature(size: CGSize) -> Int {
            var hasher = Hasher()
            hasher.combine(contentKey)
            combineCGSize(size, into: &hasher)
            switch self {
            case .text(let element):
                hasher.combine(element.content)
                hasher.combine(element.editable)
                hasher.combine(element.selectable)
                hasher.combine(element.clip)
                hasher.combine(element.markdown)
                hasher.combine(element.wrap)
#if os(macOS)
                hasher.combine(platformHorizontalTextAlignment(element.textStyle.alignment).rawValue)
                hasher.combine(element.textStyle.alignment.vertical == .center)
                hasher.combine(element.textStyle.alignment.vertical == .bottom)
                hasher.combine(FontRegistrationObserver.shared.revision)
#endif
                combineTextStyle(element.textStyle, into: &hasher)
                if let styleLink = element.style_link {
                    combineTextStyle(styleLink, into: &hasher)
                } else {
                    hasher.combine(0)
                }
            case .glassSurface(let element):
                combineDouble(element.borderRadius, into: &hasher)
                combineLiquidGlass(element.liquidGlass, into: &hasher)
            case .button(let element):
                hasher.combine(element.content)
                combineColor(element.color, into: &hasher)
                combineColor(element.hoverColor, into: &hasher)
                combineColor(element.outlineStrokeColor, into: &hasher)
                combineDouble(element.outlineStrokeWidth, into: &hasher)
                combineDouble(element.borderRadius, into: &hasher)
                combineLiquidGlass(element.liquidGlass, into: &hasher)
                combineTextStyle(element.style, into: &hasher)
            case .photoPicker(let element):
                hasher.combine(element.trigger)
                hasher.combine(element.source)
                hasher.combine(element.allowMultiple)
                hasher.combine(element.accept)
                hasher.combine(element.includeBytes)
                hasher.combine(element.maxBytesPerPhoto)
            case .checkbox(let element):
                hasher.combine(element.checked)
                combineColor(element.background, into: &hasher)
                combineColor(element.backgroundChecked, into: &hasher)
                combineColor(element.outlineColor, into: &hasher)
                combineDouble(element.outlineWidth, into: &hasher)
                combineDouble(element.borderRadius, into: &hasher)
                combineLiquidGlass(element.liquidGlass, into: &hasher)
            case .slider(let element):
                combineDouble(element.value, into: &hasher)
                combineDouble(element.step, into: &hasher)
                combineDouble(element.min, into: &hasher)
                combineDouble(element.max, into: &hasher)
                combineColor(element.accent, into: &hasher)
                combineColor(element.background, into: &hasher)
                combineDouble(element.borderRadius, into: &hasher)
                combineLiquidGlass(element.liquidGlass, into: &hasher)
            case .dropdown(let element):
                hasher.combine(element.selectedId)
                hasher.combine(element.options)
                combineColor(element.background, into: &hasher)
                combineColor(element.strokeColor, into: &hasher)
                combineDouble(element.strokeWidth, into: &hasher)
                combineDouble(element.borderRadius, into: &hasher)
                combineLiquidGlass(element.liquidGlass, into: &hasher)
                combineTextStyle(element.style, into: &hasher)
            case .radioList(let element):
                hasher.combine(element.selectedId)
                hasher.combine(element.options)
                combineTextStyle(element.style, into: &hasher)
                combineColor(element.backgroundChecked, into: &hasher)
                combineColor(element.outlineColor, into: &hasher)
                combineDouble(element.outlineWidth, into: &hasher)
                combineColor(element.background, into: &hasher)
                combineLiquidGlass(element.liquidGlass, into: &hasher)
            case .textbox(let element):
                hasher.combine(element.text)
                hasher.combine(element.focusOnMount)
                hasher.combine(element.placeholder)
                hasher.combine(element.isTextArea)
                combineColor(element.background, into: &hasher)
                combineColor(element.strokeColor, into: &hasher)
                combineDouble(element.strokeWidth, into: &hasher)
                combineDouble(element.borderRadius, into: &hasher)
                combineTextStyle(element.style, into: &hasher)
                combineColor(element.outlineColor, into: &hasher)
                combineDouble(element.outlineWidth, into: &hasher)
                combineLiquidGlass(element.liquidGlass, into: &hasher)
            case .nativeImage(let element):
                hasher.combine(element.url)
                hasher.combine(element.fit)
            case .youtubeVideo(let element):
                hasher.combine(element.url)
            case .eventBlocker(let element):
                combineColor(element.background, into: &hasher)
            }
            return hasher.finalize()
        }
    }

    struct NativeRenderItem: Identifiable {
        let id: PaxNodeId
        let zIndex: Int
        let parentFrame: PaxNodeId?
        let localTransform: CGAffineTransform
        var localProjection: PaxNativeProjection? = nil
        let size: CGSize
        let opacity: Double
        let kind: NativeLeafKind
        let mask: ResolvedNativeMask?
    }

    private struct FrameRenderNode: Identifiable {
        let inlineSession: String
        let inputPassthrough: Bool
        let id: PaxNodeId
        let zIndex: Int
        let parentFrame: PaxNodeId?
        let localTransform: CGAffineTransform
        var localProjection: PaxNativeProjection? = nil
        let size: CGSize
        let opacity: Double
        let clipContent: Bool
        let borderRadius: CGFloat
        let clipPath: CGPath?
        let clipSignature: Int
        let children: [NativeRenderNode]
    }

    private struct ScrollerRenderNode: Identifiable {
        let id: PaxNodeId
        let zIndex: Int
        let parentFrame: PaxNodeId?
        let localTransform: CGAffineTransform
        var localProjection: PaxNativeProjection? = nil
        let size: CGSize
        let opacity: Double
        let clipContent: Bool
        let borderRadius: CGFloat
        let clipSignature: Int
        let contentSize: CGSize
        let scrollX: Double
        let scrollY: Double
        let presentationScrollX: Double
        let presentationScrollY: Double
        let scrollEnabledX: Bool
        let scrollEnabledY: Bool
        let snapPointsX: [CGFloat]
        let snapPointsY: [CGFloat]
        let mask: ResolvedNativeMask?
        let children: [NativeRenderNode]
    }

    private enum NativeRenderNode: Identifiable {
        case item(NativeRenderItem)
        case frame(FrameRenderNode)
        case scroller(ScrollerRenderNode)

        var id: String {
            switch self {
            case .item(let item):
                return "item-\(item.id)"
            case .frame(let frame):
                return "frame-\(frame.id)"
            case .scroller(let scroller):
                return "scroller-\(scroller.id)"
            }
        }

        var zIndex: Int {
            switch self {
            case .item(let item):
                return item.zIndex
            case .frame(let frame):
                return frame.zIndex
            case .scroller(let scroller):
                return scroller.zIndex
            }
        }

        var numericId: PaxNodeId {
            switch self {
            case .item(let item):
                return item.id
            case .frame(let frame):
                return frame.id
            case .scroller(let scroller):
                return scroller.id
            }
        }
    }

#if os(iOS) || os(tvOS) || os(watchOS)
    typealias PlatformBaseView = UIView
    fileprivate typealias PlatformBaseViewController = UIViewController
#elseif os(macOS)
    typealias PlatformBaseView = NSView
    fileprivate typealias PlatformBaseViewController = NSViewController
#endif

    class PlatformContainerView: PlatformBaseView {
        var nativeState: PaxNativeHostState = .shared
        private let clipMaskLayer = CAShapeLayer()
#if os(iOS)
        private var glassContainerView: UIVisualEffectView?
#elseif os(macOS)
        @available(macOS 26.0, *)
        private final class GlassContainerContentView: NSView {
            override var isFlipped: Bool { true }
        }

        private var glassContainerView: NSView?
        private var glassContainerContentView: NSView?
#endif
        private struct AppliedGeometry: Equatable {
            let size: CGSize
            let localTransform: CGAffineTransform
            let projection: PaxNativeProjection?
            let zIndex: Int
            let opacity: Double
        }
        private var appliedGeometry: AppliedGeometry?
        private(set) var nativeProjection: PaxNativeProjection?
#if os(macOS)
        private var appliedViewBackedTransform: ViewBackedTransform?
        private let projectedFocusLayer = CAShapeLayer()
        private weak var projectedFocusOwner: NSView?
        private var originalFocusRingType: NSFocusRingType?
#endif
        private var appliedClipSignature: Int?
        private var inputClipPath: CGPath?
        private var nativeMaskOpacityMultiplier: Double = 1.0

        private static func clampedOpacity(_ opacity: Double) -> Double {
            min(max(opacity, 0.0), 1.0)
        }

#if os(iOS) || os(tvOS) || os(watchOS)
        override init(frame: CGRect) {
            super.init(frame: frame)
            backgroundColor = .clear
            isOpaque = false
            clipsToBounds = false
            autoresizesSubviews = false
            layer.anchorPoint = CGPoint(x: 0.0, y: 0.0)
            configureNativeTransformLayer(layer)
        }

        override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
            // UIKit converts into the layer's projective local coordinates before
            // hitTest. Masks do not constrain UIKit input, so apply the same local
            // aperture explicitly and reject a collapsed/behind-camera plane.
            guard point.x.isFinite, point.y.isFinite else { return nil }
            if let projection = nativeProjection,
               projection.inverse() == nil || projection.project(point) == nil { return nil }
            if let inputClipPath, !inputClipPath.contains(point) { return nil }
            let hitView = super.hitTest(point, with: event)
            return hitView === self ? nil : hitView
        }
#elseif os(macOS)
        override var isFlipped: Bool { true }
        override var preservesContentDuringLiveResize: Bool { false }
        override var wantsUpdateLayer: Bool { true }

        override func updateLayer() {
            // AppKit initializes backing geometry again when newly attached
            // descendants acquire layers. updateLayer runs after that pass.
            if let projection = nativeProjection {
                CATransaction.begin()
                CATransaction.setDisableActions(true)
                backingLayer.anchorPoint = .zero
                backingLayer.position = .zero
                backingLayer.transform = projection.layerTransform
                CATransaction.commit()
            }
        }

        var inputPassthrough = false

        override var visibleRect: NSRect {
            guard let projection = nativeProjection, let parent = superview else { return super.visibleRect }
            let viewport = parent.visibleRect
            guard !viewport.isEmpty else { return .zero }
            guard let local = projection.inverse()?.bounds(of: viewport) else { return bounds }
            let visible = bounds.intersection(local)
            // CGRect's disjoint intersection is .null, with an infinite origin.
            // AppKit feeds visibleRect into control layout, where that sentinel
            // can turn into NaN constraints. Empty visibility is a finite rect.
            return visible.isEmpty ? .zero : visible
        }

        override init(frame frameRect: CGRect) {
            super.init(frame: frameRect)
            wantsLayer = true
            layerContentsRedrawPolicy = .duringViewResize
            layer?.backgroundColor = NSColor.clear.cgColor
            layer?.anchorPoint = CGPoint(x: 0.0, y: 0.0)
            layer?.contentsGravity = .topLeft
            layer?.needsDisplayOnBoundsChange = true
            if let layer {
                configureNativeTransformLayer(layer)
            }
            autoresizesSubviews = false
        }

        override func hitTest(_ point: NSPoint) -> NSView? {
            if inputPassthrough { return nil }
            let hitView: NSView?
            if let projection = nativeProjection {
                guard let local = projection.inverse()?.project(point) else { return nil }
                if let inputClipPath, !inputClipPath.contains(local) { return nil }
                hitView = super.hitTest(convert(local, to: superview))
            } else {
                if let inputClipPath, !inputClipPath.contains(convert(point, from: superview)) { return nil }
                hitView = super.hitTest(point)
            }
            return hitView === self ? nil : hitView
        }

        func updateProjectedFocus(_ owner: NSView?, focused: Bool) {
            let nextOwner = nativeProjection == nil ? nil
                : (focused ? owner : (projectedFocusOwner === owner ? nil : projectedFocusOwner))
            if nextOwner !== projectedFocusOwner || nativeProjection == nil {
                if let old = projectedFocusOwner, let ring = originalFocusRingType { old.focusRingType = ring }
                originalFocusRingType = nil
            }
            projectedFocusOwner = nextOwner
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            if nativeProjection != nil, let owner = projectedFocusOwner {
                if originalFocusRingType == nil {
                    originalFocusRingType = owner.focusRingType
                    owner.focusRingType = .none
                }
                if projectedFocusLayer.superlayer == nil {
                    projectedFocusLayer.fillColor = nil
                    projectedFocusLayer.lineWidth = 3
                    projectedFocusLayer.zPosition = 2_000
                    backingLayer.addSublayer(projectedFocusLayer)
                }
                let rect = convert(owner.bounds, from: owner).insetBy(dx: 1.5, dy: 1.5)
                projectedFocusLayer.path = CGPath(roundedRect: rect, cornerWidth: 4, cornerHeight: 4, transform: nil)
                projectedFocusLayer.strokeColor = NSColor.keyboardFocusIndicatorColor.cgColor
            } else { projectedFocusLayer.path = nil }
            CATransaction.commit()
        }

        override func accessibilityFrame() -> NSRect {
            let rect = super.accessibilityFrame()
            return paxHasNativeProjection ? paxVisualScreenRect(rect) : rect
        }

#endif

        required init?(coder: NSCoder) {
            fatalError("init(coder:) has not been implemented")
        }

        var childHostView: PlatformBaseView {
#if os(iOS)
            return glassContainerView?.contentView ?? self
#elseif os(macOS)
            return glassContainerContentView ?? self
#else
            return self
#endif
        }

        var backingLayer: CALayer {
#if os(macOS)
            guard let layer = self.layer else {
                fatalError("PlatformContainerView expected backing layer")
            }
            return layer
#else
            return self.layer
#endif
        }

        func applyGlassContainerSpacing(_ spacing: CGFloat?) {
            guard let spacing else {
                return
            }
#if os(iOS)
            if #available(iOS 26.0, *) {
                let effectView: UIVisualEffectView
                if let glassContainerView {
                    effectView = glassContainerView
                } else {
                    let containerEffect = UIGlassContainerEffect()
                    let view = UIVisualEffectView(effect: containerEffect)
                    view.backgroundColor = .clear
                    view.isOpaque = false
                    view.frame = bounds
                    view.autoresizingMask = NativeRenderingLayer.fillAutoresizingMask()
                    insertSubview(view, at: 0)
                    glassContainerView = view
                    effectView = view
                }
                if let effect = effectView.effect as? UIGlassContainerEffect {
                    effect.spacing = spacing
                } else {
                    let effect = UIGlassContainerEffect()
                    effect.spacing = spacing
                    effectView.effect = effect
                }
                syncGlassContainerFrame()
            }
#elseif os(macOS)
            if #available(macOS 26.0, *) {
                let containerView: NSGlassEffectContainerView
                let contentView: NSView
                if let existingContainer = glassContainerView as? NSGlassEffectContainerView,
                   let existingContent = glassContainerContentView {
                    containerView = existingContainer
                    contentView = existingContent
                } else {
                    let container = NSGlassEffectContainerView(frame: bounds)
                    let content = GlassContainerContentView(frame: bounds)
                    container.contentView = content
                    container.wantsLayer = true
                    container.layer?.backgroundColor = NSColor.clear.cgColor
                    addSubview(container, positioned: .below, relativeTo: nil)
                    glassContainerView = container
                    glassContainerContentView = content
                    containerView = container
                    contentView = content
                }
                containerView.spacing = spacing
                syncGlassContainerFrame()
                contentView.autoresizingMask = NativeRenderingLayer.fillAutoresizingMask()
            }
#endif
        }

        private func syncGlassContainerFrame() {
#if os(iOS)
            guard let glassContainerView else {
                return
            }
            let rect = CGRect(origin: .zero, size: bounds.size)
            glassContainerView.frame = rect
            glassContainerView.bounds = rect
            glassContainerView.contentView.frame = rect
            glassContainerView.contentView.bounds = rect
#elseif os(macOS)
            guard let glassContainerView else {
                return
            }
            let rect = CGRect(origin: .zero, size: bounds.size)
            glassContainerView.frame = rect
            glassContainerView.bounds = rect
            glassContainerContentView?.frame = rect
            glassContainerContentView?.bounds = rect
#endif
        }

        func applyClip(path: CGPath?, signature: Int, borderRadius: CGFloat, clipContent: Bool) {
            if appliedClipSignature == signature {
                return
            }
            inputClipPath = clipContent ? (path ?? CGPath(roundedRect: bounds,
                cornerWidth: borderRadius, cornerHeight: borderRadius, transform: nil)) : nil
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            if !clipContent {
                backingLayer.mask = nil
                backingLayer.cornerRadius = 0
                backingLayer.masksToBounds = false
            } else if borderRadius > 0 {
                backingLayer.mask = nil
                backingLayer.cornerRadius = borderRadius
                backingLayer.masksToBounds = true
            } else if let path {
                clipMaskLayer.frame = CGRect(origin: .zero, size: bounds.size)
                clipMaskLayer.path = path
                clipMaskLayer.fillColor = platformColor(.white).cgColor
                clipMaskLayer.contents = nil
                backingLayer.mask = clipMaskLayer
                backingLayer.cornerRadius = 0
                backingLayer.masksToBounds = false
            } else {
                backingLayer.mask = nil
                backingLayer.cornerRadius = 0
                backingLayer.masksToBounds = false
            }
            CATransaction.commit()
            appliedClipSignature = signature
        }

        func applyGeometry(
            size: CGSize,
            localTransform: CGAffineTransform,
            projection: PaxNativeProjection? = nil,
            zIndex: Int,
            opacity: Double
        ) {
            let geometry = AppliedGeometry(
                size: size,
                localTransform: localTransform,
                projection: projection,
                zIndex: zIndex,
                opacity: opacity
            )
            if appliedGeometry == geometry {
                return
            }
#if os(iOS) || os(tvOS) || os(watchOS)
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            // A transformed UIView's frame is undefined. Keep native layout in
            // logical bounds and place its anchor directly; writing frame here
            // would feed the previous projection back into layout on every tick.
            let rect = CGRect(origin: .zero, size: size)
            if bounds != rect { bounds = rect }
            let position = projection == nil
                ? CGPoint(x: localTransform.tx, y: localTransform.ty) : .zero
            if layer.position != position { layer.position = position }
            if let projection {
                if !CATransform3DEqualToTransform(layer.transform, projection.layerTransform) {
                    layer.transform = projection.layerTransform
                }
            } else {
                let linear = CGAffineTransform(a: localTransform.a, b: localTransform.b,
                    c: localTransform.c, d: localTransform.d, tx: 0, ty: 0)
                if nativeProjection != nil || layer.affineTransform() != linear {
                    layer.setAffineTransform(linear)
                }
            }
            nativeProjection = projection
            if layer.zPosition != CGFloat(zIndex) { layer.zPosition = CGFloat(zIndex) }
            let effectiveOpacity = Float(Self.clampedOpacity(opacity * nativeMaskOpacityMultiplier))
            if layer.opacity != effectiveOpacity { layer.opacity = effectiveOpacity }
            CATransaction.commit()
            if appliedGeometry?.size != size { syncGlassContainerFrame() }
            appliedGeometry = geometry
            return
#elseif os(macOS)
            if let projection {
                CATransaction.begin()
                CATransaction.setDisableActions(true)
                // Keep AppKit's drawing scale local. Scaling the frame relative
                // to bounds also scales its backing stores and distorts native
                // text. visibleRect supplies the projected viewport separately.
                nativeProjection = projection
                if frameRotation != 0 { frameRotation = 0 }
                let rect = CGRect(origin: .zero, size: size)
                let visibleFrame = projection.bounds(of: rect) ?? .zero
                if frame.origin != visibleFrame.origin { setFrameOrigin(visibleFrame.origin) }
                if frame.size != size { setFrameSize(size) }
                if bounds != rect { bounds = rect }
                backingLayer.anchorPoint = .zero
                backingLayer.position = .zero
                backingLayer.transform = projection.layerTransform
                backingLayer.zPosition = CGFloat(zIndex)
                backingLayer.opacity = Float(Self.clampedOpacity(opacity * nativeMaskOpacityMultiplier))
                CATransaction.commit()
                if appliedGeometry?.size != size { syncGlassContainerFrame() }
                appliedGeometry = geometry
                appliedViewBackedTransform = nil
                needsDisplay = true
                updateProjectedFocus(projectedFocusOwner, focused: true)
                return
            }
            if nativeProjection != nil {
                nativeProjection = nil
                backingLayer.transform = CATransform3DIdentity
                appliedGeometry = nil
                updateProjectedFocus(projectedFocusOwner, focused: true)
            }
            let rect = CGRect(
                origin: CGPoint(x: localTransform.tx, y: localTransform.ty),
                size: size
            )
            let boundsRect = CGRect(origin: .zero, size: size)
            let linearTransform = CGAffineTransform(
                a: localTransform.a,
                b: localTransform.b,
                c: localTransform.c,
                d: localTransform.d,
                tx: 0,
                ty: 0
            )
            let viewBackedTransform = Self.viewBackedTransform(
                size: size,
                linearTransform: linearTransform
            )
            let rectSize = viewBackedTransform.frameSize
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            let layer = backingLayer
            let layoutChanged = appliedGeometry?.size != size
                || appliedGeometry?.localTransform != localTransform
            if layoutChanged {
                // Moving a retained control must not take AppKit's resize path.
                if frame.origin != rect.origin {
                    setFrameOrigin(rect.origin)
#if DEBUG
                    nativeState.invalidation.geometryWrites.origin += 1
#endif
                }
                if frame.size != rectSize {
                    setFrameSize(rectSize)
#if DEBUG
                    nativeState.invalidation.geometryWrites.size += 1
#endif
                }
                // AppKit can resize bounds with the frame. Restore logical content
                // coordinates after scaling; opacity/stacking updates never enter here.
                let boundsChanged = appliedGeometry == nil || bounds != boundsRect
                if boundsChanged {
                    bounds = boundsRect
#if DEBUG
                    nativeState.invalidation.geometryWrites.bounds += 1
#endif
                }
                if let layerTransform = viewBackedTransform.layerTransform {
                    if frameRotation != viewBackedTransform.frameRotationDegrees {
                        frameRotation = viewBackedTransform.frameRotationDegrees
#if DEBUG
                        nativeState.invalidation.geometryWrites.rotation += 1
#endif
                    }
                    // AppKit geometry setters may replace its backing transform.
                    if layer.affineTransform() != layerTransform {
                        layer.setAffineTransform(layerTransform)
#if DEBUG
                        nativeState.invalidation.geometryWrites.transform += 1
#endif
                    }
                } else {
                    let leavingLayerTransform = appliedViewBackedTransform?.layerTransform != nil
                    if leavingLayerTransform {
                        // Clear a shear/reflection before re-establishing AppKit's
                        // rotation. Clearing afterwards erases the visible rotation.
                        layer.setAffineTransform(.identity)
#if DEBUG
                        nativeState.invalidation.geometryWrites.transform += 1
#endif
                    }
                    if leavingLayerTransform || frameRotation != viewBackedTransform.frameRotationDegrees {
                        frameRotation = viewBackedTransform.frameRotationDegrees
#if DEBUG
                        nativeState.invalidation.geometryWrites.rotation += 1
#endif
                    }
                }
                appliedViewBackedTransform = viewBackedTransform
            }
            if layer.zPosition != CGFloat(zIndex) {
                layer.zPosition = CGFloat(zIndex)
#if DEBUG
                nativeState.invalidation.geometryWrites.stacking += 1
#endif
            }
            let effectiveOpacity = Float(Self.clampedOpacity(opacity * nativeMaskOpacityMultiplier))
            if layer.opacity != effectiveOpacity {
                layer.opacity = effectiveOpacity
#if DEBUG
                nativeState.invalidation.geometryWrites.opacity += 1
#endif
            }
            CATransaction.commit()
            if appliedGeometry?.size != size { syncGlassContainerFrame() }
            appliedGeometry = geometry
#endif
        }

        func applyNativeMaskOpacityMultiplier(_ multiplier: Double) {
            let clamped = Self.clampedOpacity(multiplier)
            guard abs(nativeMaskOpacityMultiplier - clamped) > 0.0001 else {
                return
            }
            nativeMaskOpacityMultiplier = clamped
            let baseOpacity = appliedGeometry?.opacity ?? 1.0
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            backingLayer.opacity = Float(Self.clampedOpacity(baseOpacity * nativeMaskOpacityMultiplier))
            CATransaction.commit()
        }

#if os(macOS)
        private struct ViewBackedTransform {
            let frameSize: CGSize
            let frameRotationDegrees: CGFloat
            let layerTransform: CGAffineTransform?
        }

        private static func viewBackedTransform(
            size: CGSize,
            linearTransform: CGAffineTransform
        ) -> ViewBackedTransform {
            let scaleX = hypot(linearTransform.a, linearTransform.b)
            let scaleY = hypot(linearTransform.c, linearTransform.d)
            let determinant = linearTransform.a * linearTransform.d - linearTransform.b * linearTransform.c
            let columnDot = linearTransform.a * linearTransform.c + linearTransform.b * linearTransform.d
            let shear = abs(columnDot) / max(scaleX * scaleY, CGFloat.ulpOfOne)

            guard scaleX.isFinite,
                  scaleY.isFinite,
                  scaleX > CGFloat.ulpOfOne,
                  scaleY > CGFloat.ulpOfOne,
                  determinant > CGFloat.ulpOfOne,
                  shear < 0.001
            else {
                return ViewBackedTransform(
                    frameSize: size,
                    frameRotationDegrees: 0,
                    layerTransform: linearTransform
                )
            }

            let radians = atan2(linearTransform.b, linearTransform.a)
            return ViewBackedTransform(
                frameSize: CGSize(width: size.width * scaleX, height: size.height * scaleY),
                frameRotationDegrees: radians * 180.0 / .pi,
                layerTransform: nil
            )
        }
#endif
    }

    private static func attachPlatformSubview(_ child: PlatformBaseView, to parent: PlatformBaseView) {
        if child.superview !== parent {
            child.removeFromSuperview()
            parent.addSubview(child)
        }
    }

    fileprivate static func orderPlatformSubviews(_ orderedSubviews: [PlatformBaseView], in parent: PlatformBaseView) {
        guard orderedSubviews.count > 1 else {
            return
        }
        let orderedSet = Set(orderedSubviews.map { ObjectIdentifier($0) })
        let currentSubviews = parent.subviews.filter { orderedSet.contains(ObjectIdentifier($0)) }
        guard currentSubviews.count == orderedSubviews.count else {
            return
        }
        let alreadyOrdered = zip(currentSubviews, orderedSubviews).allSatisfy { current, expected in
            current === expected
        }
        guard !alreadyOrdered else {
            return
        }

        // AppKit and UIKit hit-test by subview order, not layer.zPosition. Rebuild the
        // sibling order from the sorted Pax render tree so native hit testing follows z-order.
        for child in orderedSubviews {
#if os(iOS) || os(tvOS) || os(watchOS)
            parent.bringSubviewToFront(child)
#elseif os(macOS)
            parent.addSubview(child, positioned: .above, relativeTo: nil)
#endif
        }
    }

    final class PlatformMaskedLeafView: PlatformContainerView {
        private var currentMaskLayer: CALayer?
        private var pointerMask: ResolvedNativeMask?
#if os(macOS)
        private let snapshotLayer = CALayer()
        private var appliedSnapshotSignature: Int?
        private var snapshotSourceImage: CGImage?
#endif
        private var appliedMaskSignature: UInt64?
        private var appliedMaskSize: CGSize = .zero
        private var contentKey: String?
        private var contentView: PlatformBaseView?
        private var appliedContentSignature: Int?
        private var debugLeafId: PaxNodeId = 0
#if os(macOS)
        var siblingOrder = 0

        var hasActiveNativeInteraction: Bool {
            if let responder = window?.firstResponder as? NSView,
               responder.isDescendant(of: self) { return true }
            return (contentView as? PaxNativeTextLeafView)?.hasSelection ?? false
        }

        func canDetach(item: NativeRenderItem) -> Bool {
            guard item.kind.liquidGlass == nil, !hasActiveNativeInteraction,
                  !paxHasNativeProjection else { return false }
            switch item.kind {
            case .text(let element):
                guard !element.editable, let text = contentView as? PaxNativeTextLeafView else { return false }
                return text.canDetachFromScene(clip: element.clip)
            case .nativeImage:
                return true
            default:
                // Form controls keep their keyboard-navigation and native state.
                return false
            }
        }
#endif

#if os(iOS) || os(tvOS) || os(watchOS)
        override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
            if nativeMaskOccludesPoint(pointerMask, point: point) { return nil }
            return super.hitTest(point, with: event)
        }
#elseif os(macOS)
        override func hitTest(_ point: NSPoint) -> NSView? {
            guard contentKey != "text-static" else {
                return nil
            }
            let local: NSPoint
            if let nativeProjection {
                guard let projected = nativeProjection.inverse()?.project(point) else { return nil }
                local = projected
            } else { local = convert(point, from: superview) }
            if nativeMaskOccludesPoint(pointerMask, point: local) { return nil }
            let hitView = super.hitTest(point)
            return hitView === self ? nil : hitView
        }
#endif

        func update(item: NativeRenderItem) {
            pointerMask = item.mask
            debugLeafId = item.id
            ensureContentView(for: item.kind)
            if let contentView {
                let rect = CGRect(origin: .zero, size: item.size)
                if contentView.frame != rect {
                    contentView.frame = rect
                }
                if contentView.bounds != rect { contentView.bounds = rect }
            }
            let contentSignature = item.kind.contentSignature(size: item.size)
            if let contentView, appliedContentSignature != contentSignature {
                NativeRenderingLayer.updatePlatformLeafView(
                    contentView,
                    for: item.kind,
                    size: item.size
                )
                appliedContentSignature = contentSignature
            }
#if os(macOS)
            if paxHasNativeProjection, let responder = window?.firstResponder as? NSView,
               responder.isDescendant(of: self) {
                updateProjectedFocus(contentView, focused: true)
            }
            updateSnapshot(for: item, contentSignature: contentSignature)
            updateMask(maskInSnapshotCoordinates(item.mask))
#else
            updateMask(item.mask)
#endif
        }

        private func ensureContentView(for kind: NativeLeafKind) {
            let desiredKey = kind.wrapsLiquidGlass ? "liquid-glass-\(kind.contentKey)" : kind.contentKey
            if contentKey == desiredKey, contentView != nil {
                return
            }

            contentView?.removeFromSuperview()
            let view = NativeRenderingLayer.makePlatformLeafView(for: kind)
            view.frame = bounds
            view.autoresizingMask = NativeRenderingLayer.fillAutoresizingMask()
            disableNativeLayerImplicitActions(view.layer)
            NativeRenderingLayer.attachPlatformSubview(view, to: self)
            contentView = view
            contentKey = desiredKey
            appliedContentSignature = nil
#if os(macOS)
            appliedSnapshotSignature = nil
#endif
        }

#if os(macOS)
        private func maskInSnapshotCoordinates(_ mask: ResolvedNativeMask?) -> ResolvedNativeMask? {
            guard let mask, snapshotLayer.superlayer != nil else { return mask }
            let rect = snapshotLayer.frame
            if rect == CGRect(origin: .zero, size: mask.size) { return mask }
            let translation = CGAffineTransform(translationX: -rect.minX, y: -rect.minY)
            var signature = Hasher()
            signature.combine(mask.signature)
            combineCGFloat(rect.minX, into: &signature)
            combineCGFloat(rect.minY, into: &signature)
            combineCGSize(rect.size, into: &signature)
            return ResolvedNativeMask(
                signature: UInt64(bitPattern: Int64(signature.finalize())), size: rect.size,
                holes: mask.holes.map { hole in
                    let path = hole.path.applying(translation)
                    let clips = hole.clips.map { $0.applying(translation) }
                    return ResolvedMaskHole(signature: hole.signature, path: path, clips: clips,
                                            cgPath: path.cgPath, clipCGPaths: clips.map(\.cgPath),
                                            opacity: hole.opacity)
                }
            )
        }

        private func updateSnapshot(for item: NativeRenderItem, contentSignature: Int) {
            guard let contentView else {
                return
            }
            // A projective host must retain live selection/caret painting. Its
            // layer mask clips the actual native subtree, including focus feedback.
            let shouldUseSnapshot: Bool
            if case .text(let text) = item.kind {
                shouldUseSnapshot = item.mask != nil && !text.editable && !paxHasNativeProjection
            } else {
                shouldUseSnapshot = false
            }
            if !shouldUseSnapshot {
                guard snapshotLayer.superlayer != nil || appliedSnapshotSignature != nil else { return }
                snapshotLayer.removeFromSuperlayer()
                snapshotLayer.contents = nil
                snapshotLayer.mask = nil
                appliedSnapshotSignature = nil
                snapshotSourceImage = nil
                if contentView.isHidden { contentView.isHidden = false }
                if contentView.alphaValue != 1.0 { contentView.alphaValue = 1.0 }
                if contentView.layer?.opacity != 1.0 { contentView.layer?.opacity = 1.0 }
                return
            }

            if snapshotLayer.superlayer == nil {
                snapshotLayer.zPosition = 1_000
                snapshotLayer.contentsGravity = .resize
                backingLayer.addSublayer(snapshotLayer)
            }

            // Text's paint bounds can exceed its layout bounds. Switching to an
            // occlusion snapshot must preserve those pixels and the same local origin.
            let rect = (contentView as? PaxNativeTextLeafView)?.paintBounds
                ?? CGRect(origin: .zero, size: item.size)
            let scale = Self.currentMaskScale()
            var signature = Hasher()
            signature.combine(contentSignature)
            signature.combine(item.id)
            combineCGFloat(scale, into: &signature)
            let snapshotSignature = signature.finalize()
            if appliedSnapshotSignature != snapshotSignature {
                let previousAlpha = contentView.alphaValue
                let previousHidden = contentView.isHidden
                if contentView.isHidden { contentView.isHidden = false }
                if contentView.alphaValue != 1.0 { contentView.alphaValue = 1.0 }
                if contentView.layer?.opacity != 1.0 { contentView.layer?.opacity = 1.0 }
                contentView.layoutSubtreeIfNeeded()
                let pixelWidth = max(Int(ceil(rect.width * scale)), 1)
                let pixelHeight = max(Int(ceil(rect.height * scale)), 1)
                if let rep = NSBitmapImageRep(
                    bitmapDataPlanes: nil,
                    pixelsWide: pixelWidth,
                    pixelsHigh: pixelHeight,
                    bitsPerSample: 8,
                    samplesPerPixel: 4,
                    hasAlpha: true,
                    isPlanar: false,
                    colorSpaceName: .deviceRGB,
                    bitmapFormat: [],
                    bytesPerRow: 0,
                    bitsPerPixel: 0
                ) {
                    rep.size = rect.size
                    contentView.cacheDisplay(in: rect, to: rep)
                    snapshotSourceImage = rep.cgImage
                    snapshotLayer.contents = rep.cgImage
                    appliedSnapshotSignature = snapshotSignature
                    // New pixels need the existing mask reapplied even when its geometry is unchanged.
                    appliedMaskSignature = nil
                }
                if contentView.isHidden != previousHidden { contentView.isHidden = previousHidden }
                if contentView.alphaValue != previousAlpha { contentView.alphaValue = previousAlpha }
            }

            CATransaction.begin()
            CATransaction.setDisableActions(true)
            if snapshotLayer.frame != rect { snapshotLayer.frame = rect }
            if snapshotLayer.contentsScale != scale { snapshotLayer.contentsScale = scale }
            if snapshotLayer.isHidden { snapshotLayer.isHidden = false }
            CATransaction.commit()
            if contentView.isHidden { contentView.isHidden = false }
            if contentView.alphaValue != 0.0 { contentView.alphaValue = 0.0 }
            if contentView.layer?.opacity != 0.0 { contentView.layer?.opacity = 0.0 }
        }
#endif

        private static func currentMaskScale() -> CGFloat {
            currentNativeMaskScale()
        }

        private func applyRasterizedMaskImage(
            _ image: CGImage?,
            payload: RasterizedNativeMaskPayload,
            scale: CGFloat
        ) {
            let layer = backingLayer
            NativeMaskDebug.log("apply id=\(debugLeafId) key=\(contentKey ?? "?") sig=\(payload.signature) holes=\(payload.holes.count) size=\(payload.size.width)x\(payload.size.height)")
            let nextMaskLayer: CALayer? = {
                guard let image else {
                    return nil
                }
                let maskLayer = CALayer()
                maskLayer.frame = CGRect(origin: .zero, size: payload.size)
                maskLayer.contents = image
                maskLayer.contentsScale = scale
                maskLayer.contentsGravity = .resize
                return maskLayer
            }()
            CATransaction.begin()
            CATransaction.setDisableActions(true)
#if os(macOS)
            if snapshotLayer.superlayer != nil {
                if let snapshotSourceImage, let image {
                    snapshotLayer.contents = compositedMaskedSnapshotImage(
                        snapshot: snapshotSourceImage,
                        mask: image,
                        size: payload.size,
                        scale: scale
                    ) ?? snapshotSourceImage
                } else {
                    snapshotLayer.contents = nil
                }
                snapshotLayer.mask = nil
                layer.mask = nil
            } else {
                layer.mask = nextMaskLayer
                snapshotLayer.mask = nil
            }
#else
            layer.mask = nextMaskLayer
#endif
            layer.rasterizationScale = scale
            CATransaction.commit()
            currentMaskLayer = nextMaskLayer
            self.appliedMaskSignature = payload.signature
            self.appliedMaskSize = payload.size
        }

        private func updateMask(_ mask: ResolvedNativeMask?) {
            pointerMask = mask
            let layer = backingLayer
            guard let mask else {
                guard appliedMaskSignature != nil || currentMaskLayer != nil
                    || layer.mask != nil else { return }
                NativeMaskDebug.log("clear id=\(debugLeafId) key=\(contentKey ?? "?")")
                appliedMaskSignature = nil
                appliedMaskSize = .zero
                currentMaskLayer = nil
                CATransaction.begin()
                CATransaction.setDisableActions(true)
                layer.mask = nil
#if os(macOS)
                snapshotLayer.mask = nil
#endif
                CATransaction.commit()
                return
            }

            NativeMaskDebug.log("request id=\(debugLeafId) key=\(contentKey ?? "?") sig=\(mask.signature) holes=\(mask.holes.count) size=\(mask.size.width)x\(mask.size.height)")
            if appliedMaskSignature == mask.signature && appliedMaskSize == mask.size {
                return
            }
            let payload = rasterPayload(from: mask)
            let scale = Self.currentMaskScale()
            // Occlusion is part of this frame's presentation. Publishing a raster
            // later lets native text show through an already-visible GPU panel.
            let image = cachedRasterizedMaskImage(payload: payload, scale: scale)
            applyRasterizedMaskImage(image, payload: payload, scale: scale)
        }
    }

#if os(iOS) || os(tvOS) || os(watchOS)
    private protocol PlatformScrollerDelegate: UIScrollViewDelegate {}
#elseif os(macOS)
    private protocol PlatformScrollerDelegate {}
#endif

    private final class PlatformScrollerView: PlatformContainerView, PlatformScrollerDelegate {
        private let scrollerId: PaxNodeId
#if os(iOS) || os(tvOS) || os(watchOS)
        private final class TouchObservingGestureRecognizer:
            UIGestureRecognizer,
            UIGestureRecognizerDelegate
        {
            enum Phase {
                case began
                case moved
                case ended
                case cancelled
            }

            typealias TouchHandler = (Phase, Set<UITouch>, UIEvent?) -> Void

            private let touchHandler: TouchHandler
            private var activeTouchIdentifiers: Set<ObjectIdentifier> = []

            init(touchHandler: @escaping TouchHandler) {
                self.touchHandler = touchHandler
                super.init(target: nil, action: nil)
                delegate = self
                cancelsTouchesInView = false
                delaysTouchesBegan = false
                delaysTouchesEnded = false
            }

            required init?(coder: NSCoder) {
                fatalError("init(coder:) has not been implemented")
            }

            override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
                activeTouchIdentifiers.formUnion(touches.map(ObjectIdentifier.init))
                touchHandler(.began, touches, event)
            }

            override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent) {
                touchHandler(.moved, touches, event)
            }

            override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent) {
                touchHandler(.ended, touches, event)
                activeTouchIdentifiers.subtract(touches.map(ObjectIdentifier.init))
                if activeTouchIdentifiers.isEmpty {
                    state = .failed
                }
            }

            override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent) {
                touchHandler(.cancelled, touches, event)
                activeTouchIdentifiers.subtract(touches.map(ObjectIdentifier.init))
                if activeTouchIdentifiers.isEmpty {
                    state = .failed
                }
            }

            override func reset() {
                activeTouchIdentifiers.removeAll()
                super.reset()
            }

            override func canPrevent(_ preventedGestureRecognizer: UIGestureRecognizer) -> Bool {
                false
            }

            override func canBePrevented(
                by preventingGestureRecognizer: UIGestureRecognizer
            ) -> Bool {
                false
            }

            func gestureRecognizer(
                _ gestureRecognizer: UIGestureRecognizer,
                shouldReceive touch: UITouch
            ) -> Bool {
                // Only the innermost scroller owns a sequence. Native controls dispatch
                // their own actions; forwarding their touches would activate twice too.
                var candidate = touch.view
                while let current = candidate, current !== view {
                    if current is UIControl || current is UIScrollView {
                        return false
                    }
                    candidate = current.superview
                }
                return candidate === view
            }

            func gestureRecognizer(
                _ gestureRecognizer: UIGestureRecognizer,
                shouldRecognizeSimultaneouslyWith otherGestureRecognizer: UIGestureRecognizer
            ) -> Bool {
                true
            }
        }

        private final class TouchForwardingScrollView: UIScrollView {
            private var lastTouchPositions: [Int64: CGPoint] = [:]
            private var activeTapTouchIdentifier: Int64?
            private var activeTapStartPosition: CGPoint?
            private var scrollDidWin = false
            private let tapMovementTolerance: CGFloat = 10.0
            private lazy var touchObserver = TouchObservingGestureRecognizer {
                [weak self] phase, touches, event in
                guard let self else {
                    return
                }
                switch phase {
                case .began:
                    observeTouchesBegan(touches, with: event)
                case .moved:
                    observeTouchesMoved(touches, with: event)
                case .ended:
                    observeTouchesEnded(touches, with: event)
                case .cancelled:
                    observeTouchesCancelled(touches, with: event)
                }
            }

            override init(frame: CGRect) {
                super.init(frame: frame)
                addGestureRecognizer(touchObserver)
            }

            required init?(coder: NSCoder) {
                fatalError("init(coder:) has not been implemented")
            }

            private func touchIdentifier(for touch: UITouch) -> Int64 {
                Int64(bitPattern: UInt64(UInt(bitPattern: Unmanaged.passUnretained(touch).toOpaque())))
            }

            private func sortedTouches(_ touches: some Sequence<UITouch>) -> [UITouch] {
                touches.sorted { touchIdentifier(for: $0) < touchIdentifier(for: $1) }
            }

            private func orderedActiveTouches(
                changedTouches: Set<UITouch>,
                event: UIEvent?
            ) -> [UITouch] {
                let changedIdentifiers = Set(changedTouches.map(touchIdentifier(for:)))
                let activeTouches = event?.allTouches?.filter { touch in
                    touch.phase != .ended && touch.phase != .cancelled
                } ?? Array(changedTouches)
                let orderedChangedTouches = sortedTouches(changedTouches)
                let orderedRemainingTouches = sortedTouches(activeTouches.filter { touch in
                    !changedIdentifiers.contains(touchIdentifier(for: touch))
                })
                return orderedChangedTouches + orderedRemainingTouches
            }

            private func paxPoint(for touch: UITouch) -> CGPoint {
                let touchWindow = touch.view?.window ?? window
                let windowPoint = touch.preciseLocation(in: touchWindow)
                return NativeInterruptDispatcher.shared.convertWindowPoint(
                    windowPoint,
                    in: touchWindow
                ) ?? windowPoint
            }

            private func touchMessage(for touch: UITouch) -> TouchInterruptMessage {
                let identifier = touchIdentifier(for: touch)
                let point = paxPoint(for: touch)
                let lastPoint = lastTouchPositions[identifier] ?? point
                let message = TouchInterruptMessage(
                    x: Double(point.x),
                    y: Double(point.y),
                    identifier: identifier,
                    deltaX: Double(point.x - lastPoint.x),
                    deltaY: Double(point.y - lastPoint.y)
                )
                lastTouchPositions[identifier] = point
                return message
            }

            private func clearTouch(_ touch: UITouch) {
                let identifier = touchIdentifier(for: touch)
                lastTouchPositions.removeValue(forKey: identifier)
            }

            func markScrollGestureRecognized() {
                scrollDidWin = true
                activeTapTouchIdentifier = nil
                activeTapStartPosition = nil
            }

            private func observeTouchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
                if lastTouchPositions.isEmpty {
                    scrollDidWin = false
                }
                let activeTouches = orderedActiveTouches(changedTouches: touches, event: event)
                activeTapTouchIdentifier = activeTouches.count == 1 && touches.count == 1
                    ? activeTouches.first.map(touchIdentifier(for:))
                    : nil
                activeTapStartPosition = activeTapTouchIdentifier == nil
                    ? nil
                    : activeTouches.first.map(paxPoint(for:))
                let messages = activeTouches.map(touchMessage(for:))
                if !messages.isEmpty {
                    dispatchTouchStart(touches: messages)
                }
            }

            private func observeTouchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
                if let activeTapTouchIdentifier, let activeTapStartPosition,
                   let activeTouch = event?.allTouches?.first(where: {
                       touchIdentifier(for: $0) == activeTapTouchIdentifier
                   }) {
                    let point = paxPoint(for: activeTouch)
                    if hypot(
                        point.x - activeTapStartPosition.x,
                        point.y - activeTapStartPosition.y
                    ) > tapMovementTolerance {
                        self.activeTapTouchIdentifier = nil
                        self.activeTapStartPosition = nil
                    }
                }
                let messages = orderedActiveTouches(changedTouches: touches, event: event)
                    .map(touchMessage(for:))
                if !messages.isEmpty {
                    dispatchTouchMove(touches: messages)
                }
            }

            private func observeTouchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
                let orderedTouches = sortedTouches(touches)
                let endedMessages = orderedTouches.map(touchMessage(for:))
                if !endedMessages.isEmpty {
                    dispatchTouchEnd(touches: endedMessages)
                }

                let remainingTouches = event?.allTouches?.filter { touch in
                    touch.phase != .ended && touch.phase != .cancelled
                } ?? []
                if !scrollDidWin,
                   remainingTouches.isEmpty,
                   endedMessages.count == 1,
                   endedMessages.first?.identifier == activeTapTouchIdentifier,
                   let tap = endedMessages.first {
                    dispatchTap(x: tap.x, y: tap.y)
                }

                activeTapTouchIdentifier = nil
                activeTapStartPosition = nil
                for touch in orderedTouches {
                    clearTouch(touch)
                }
            }

            private func observeTouchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
                let orderedTouches = sortedTouches(touches)
                let cancelledMessages = orderedTouches.map(touchMessage(for:))
                if !cancelledMessages.isEmpty {
                    dispatchTouchCancel(touches: cancelledMessages)
                }
                scrollDidWin = true
                activeTapTouchIdentifier = nil
                activeTapStartPosition = nil
                for touch in orderedTouches {
                    clearTouch(touch)
                }
            }
        }

        private let scrollView = TouchForwardingScrollView(frame: .zero)
        private let innerContentView = UIView()
#elseif os(macOS)
        private final class FlippedContentView: NSView {
            override var isFlipped: Bool { true }
            override var preservesContentDuringLiveResize: Bool { false }

            override func hitTest(_ point: NSPoint) -> NSView? {
                let hitView = super.hitTest(point)
                return hitView === self ? nil : hitView
            }
        }
        private final class PointerForwardingScrollView: NSScrollView {
            var pointerInterruptHandler: ((String, NSEvent) -> Void)?
            var scrollEnabledX = true
            var scrollEnabledY = true
            private var forwardsWheelSequence = false
            override var preservesContentDuringLiveResize: Bool { false }

            override func scrollWheel(with event: NSEvent) {
                if PaxWheelInput.forward(event, from: self) {
                    return
                }
                let dx = abs(event.scrollingDeltaX)
                let dy = abs(event.scrollingDeltaY)
                if dx > 0 || dy > 0 {
                    // Elasticity alone does not make NSScrollView hand an
                    // orthogonal gesture to its parent. Decide before AppKit
                    // takes ownership of the native tracking/momentum loop.
                    forwardsWheelSequence = (!scrollEnabledX && !scrollEnabledY)
                        || (dy > dx && !scrollEnabledY)
                        || (dx > dy && !scrollEnabledX)
                }
                // Keep zero-delta phase/end events with the same recipient.
                // Forward the original event, preserving precise deltas and
                // native phase/momentum semantics rather than synthesizing input.
                if forwardsWheelSequence {
                    nextResponder?.scrollWheel(with: event)
                } else {
                    super.scrollWheel(with: event)
                }
                if event.phase.contains(.ended) || event.phase.contains(.cancelled)
                    || event.momentumPhase.contains(.ended) {
                    forwardsWheelSequence = false
                }
            }

            override func acceptsFirstMouse(for event: NSEvent?) -> Bool {
                true
            }

            override func hitTest(_ point: NSPoint) -> NSView? {
                guard let hitView = super.hitTest(point) else {
                    return nil
                }
                return shouldForwardPointerHit(hitView) ? self : hitView
            }

            private func shouldForwardPointerHit(_ hitView: NSView) -> Bool {
                hitView === self
                    || hitView === contentView
                    || hitView === documentView
                    || hitView is FlippedContentView
                    || hitView is PlatformContainerView
            }

            override func mouseDown(with event: NSEvent) {
                pointerInterruptHandler?("MouseDown", event)
                super.mouseDown(with: event)
            }

            override func mouseDragged(with event: NSEvent) {
                pointerInterruptHandler?("MouseMove", event)
                super.mouseDragged(with: event)
            }

            override func mouseMoved(with event: NSEvent) {
                pointerInterruptHandler?("MouseMove", event)
                super.mouseMoved(with: event)
            }

            override func mouseUp(with event: NSEvent) {
                pointerInterruptHandler?("MouseUp", event)
                pointerInterruptHandler?("Click", event)
                super.mouseUp(with: event)
            }
        }
        private let scrollView = PointerForwardingScrollView()
        private let innerContentView = FlippedContentView()
        private var scrollObserver: NSObjectProtocol?
        private var liveScrollStartObserver: NSObjectProtocol?
        private var liveScrollEndObserver: NSObjectProtocol?
        private var pendingSnapWorkItem: DispatchWorkItem?
        private let macSnapQuietDelay: TimeInterval = 0.22
        private var macSnapTimer: Timer?
        private var isLiveScrolling = false
        private var lastNativeScrollTime: TimeInterval = 0
        private var lastMacClipOrigin: CGPoint = .zero
#endif
        private let canvasHostViewInternal = PlatformContainerView(frame: .zero)
        private let contentHostViewInternal = PlatformContainerView(frame: .zero)
        private var appliedContentSize: CGSize = .zero
        private var appliedScrollEnabledX: Bool?
        private var appliedScrollEnabledY: Bool?
        private var appliedSnapPointsX: [CGFloat] = []
        private var appliedSnapPointsY: [CGFloat] = []
        private var appliedScrollPosition: CGPoint = .zero
        private var inputPositiveClipPaths: [CGPath] = []
        private var pointerMask: ResolvedNativeMask?
#if os(iOS) || os(tvOS) || os(watchOS)
        private var pendingIOSSnapTarget: CGPoint?
        private var isProgrammaticSnapAnimating = false
        private var iosSnapGeneration: UInt64 = 0
        private var iosSnapDisplayLink: CADisplayLink?
        private var iosSnapStartPosition: CGPoint = .zero
        private var iosSnapTargetPosition: CGPoint = .zero
        private var iosSnapStartTime: CFTimeInterval = 0
        private var iosSnapDuration: TimeInterval = 0
#elseif os(macOS)
        private var isMacSnapActive = false
        private var hasNativeSnapPoints: Bool {
            !appliedSnapPointsX.isEmpty || !appliedSnapPointsY.isEmpty
        }
        private var macScrollSequence: UInt64 = 0
        private var macSnapStartPosition: CGPoint = .zero
        private var macSnapTargetPosition: CGPoint = .zero
        private var macSnapStartTime: TimeInterval = 0
        private var macSnapDuration: TimeInterval = 0
#endif
        private var appliedMaskSignature: UInt64?
        private var appliedMaskSize: CGSize = .zero
        private var currentNativeMaskLayer: CALayer?
        private let positiveClipMaskLayer = CAShapeLayer()
        private var appliedPositiveClipSignature: Int?
        private var suppressScrollEvents = false
        private var hasAppliedInitialScrollPosition = false

        var contentHostView: PlatformContainerView { contentHostViewInternal }

        private func applyScrollerMaskOpacityMultiplier(_ multiplier: Double) {
            canvasHostViewInternal.applyNativeMaskOpacityMultiplier(1.0)
            contentHostViewInternal.applyNativeMaskOpacityMultiplier(multiplier)
            nativeState.scrollers.setCanvasOpacityMultiplier(
                id: scrollerId,
                multiplier: multiplier
            )
        }

        init(id: PaxNodeId, state: PaxNativeHostState) {
            self.scrollerId = id
            super.init(frame: .zero)
            nativeState = state
            canvasHostViewInternal.nativeState = state
            contentHostViewInternal.nativeState = state
#if os(iOS) || os(tvOS) || os(watchOS)
            scrollView.delegate = self
            scrollView.showsVerticalScrollIndicator = false
            scrollView.showsHorizontalScrollIndicator = false
            scrollView.backgroundColor = .clear
            scrollView.isOpaque = false
            scrollView.isMultipleTouchEnabled = true
            scrollView.alwaysBounceVertical = true
            scrollView.alwaysBounceHorizontal = true
            scrollView.clipsToBounds = true
            scrollView.layer.masksToBounds = true
            scrollView.contentInsetAdjustmentBehavior = .never
            innerContentView.backgroundColor = .clear
            innerContentView.isOpaque = false
            scrollView.addSubview(innerContentView)
#elseif os(macOS)
            scrollView.wantsLayer = true
            scrollView.layerContentsRedrawPolicy = .duringViewResize
            scrollView.hasVerticalScroller = false
            scrollView.hasHorizontalScroller = false
            scrollView.drawsBackground = false
            scrollView.autohidesScrollers = true
            scrollView.pointerInterruptHandler = { [weak self] type, event in
                self?.dispatchMacPointerInterrupt(type, event: event)
            }
            scrollView.layer?.masksToBounds = true
            scrollView.layer?.contentsGravity = .topLeft
            scrollView.layer?.needsDisplayOnBoundsChange = true
            disableNativeLayerImplicitActions(scrollView.layer)
            scrollView.contentView.wantsLayer = true
            scrollView.contentView.layerContentsRedrawPolicy = .duringViewResize
            scrollView.contentView.layer?.masksToBounds = true
            scrollView.contentView.layer?.contentsGravity = .topLeft
            scrollView.contentView.layer?.needsDisplayOnBoundsChange = true
            disableNativeLayerImplicitActions(scrollView.contentView.layer)
            innerContentView.wantsLayer = true
            innerContentView.layerContentsRedrawPolicy = .duringViewResize
            innerContentView.layer?.contentsGravity = .topLeft
            innerContentView.layer?.needsDisplayOnBoundsChange = true
            disableNativeLayerImplicitActions(innerContentView.layer)
            scrollView.contentView.postsBoundsChangedNotifications = true
            scrollView.documentView = innerContentView
            scrollObserver = NotificationCenter.default.addObserver(
                forName: NSView.boundsDidChangeNotification,
                object: scrollView.contentView,
                queue: .main
            ) { [weak self] _ in
                self?.handleScroll()
            }
            liveScrollStartObserver = NotificationCenter.default.addObserver(
                forName: NSScrollView.willStartLiveScrollNotification,
                object: scrollView,
                queue: .main
            ) { [weak self] _ in
                self?.isLiveScrolling = true
                self?.beginMacUserScroll()
            }
            liveScrollEndObserver = NotificationCenter.default.addObserver(
                forName: NSScrollView.didEndLiveScrollNotification,
                object: scrollView,
                queue: .main
            ) { [weak self] _ in
                self?.isLiveScrolling = false
                self?.lastNativeScrollTime = Date().timeIntervalSinceReferenceDate
                // Generic NSScrollView has no UIKit-style target-content-offset
                // hook. Let AppKit finish live/momentum scrolling, then snap the
                // resting clip origin so native momentum does not fight us.
                self?.snapMacScrollPosition(animated: true)
            }
#endif

            canvasHostViewInternal.isHidden = false
            contentHostViewInternal.isHidden = false
#if os(iOS) || os(tvOS) || os(watchOS)
            canvasHostViewInternal.isUserInteractionEnabled = false
            canvasHostViewInternal.layer.zPosition = 0
            contentHostViewInternal.layer.zPosition = 1
#elseif os(macOS)
            canvasHostViewInternal.layer?.zPosition = 0
            contentHostViewInternal.layer?.zPosition = 1
#endif
            innerContentView.addSubview(canvasHostViewInternal)
            innerContentView.addSubview(contentHostViewInternal)
            addSubview(scrollView)

            nativeState.scrollers.register(
                id: scrollerId,
                canvasHost: canvasHostViewInternal,
                contentHost: contentHostViewInternal,
                scrollUpdater: { [weak self] position in
                    self?.updateScrollPosition(position)
                }
            )
        }

        required init?(coder: NSCoder) {
            fatalError("init(coder:) has not been implemented")
        }

        deinit {
#if os(macOS)
            if let scrollObserver {
                NotificationCenter.default.removeObserver(scrollObserver)
            }
            if let liveScrollStartObserver {
                NotificationCenter.default.removeObserver(liveScrollStartObserver)
            }
            if let liveScrollEndObserver {
                NotificationCenter.default.removeObserver(liveScrollEndObserver)
            }
#endif
            nativeState.scrollers.unregister(id: scrollerId)
#if os(macOS)
            cancelMacSnap()
#endif
        }

#if os(iOS) || os(tvOS) || os(watchOS)
        override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
            guard inputPositiveClipPaths.allSatisfy({ $0.contains(point) }),
                  !nativeMaskOccludesPoint(pointerMask, point: point) else { return nil }
            return super.hitTest(point, with: event)
        }

        override func layoutSubviews() {
            super.layoutSubviews()
            scrollView.frame = bounds
        }
#elseif os(macOS)
        override func hitTest(_ point: NSPoint) -> NSView? {
            // AppKit tests subviews even where a layer mask hides the entire
            // island. Both masks use viewport coordinates before scrolling.
            if pointerMask != nil || !inputPositiveClipPaths.isEmpty {
                let local: NSPoint
                if let nativeProjection {
                    guard let projected = nativeProjection.inverse()?.project(point) else { return nil }
                    local = projected
                } else {
                    local = convert(point, from: superview)
                }
                guard inputPositiveClipPaths.allSatisfy({ $0.contains(local) }),
                      !nativeMaskOccludesPoint(pointerMask, point: local) else { return nil }
            }
            return super.hitTest(point)
        }

        override func applyGeometry(size: CGSize, localTransform: CGAffineTransform,
                                    projection: PaxNativeProjection? = nil,
                                    zIndex: Int, opacity: Double) {
            // Fractional placement can realign AppKit's clip origin to backing pixels.
            let wasSuppressing = suppressScrollEvents
            suppressScrollEvents = true
            defer { suppressScrollEvents = wasSuppressing }
            super.applyGeometry(size: size, localTransform: localTransform,
                                projection: projection,
                                zIndex: zIndex, opacity: opacity)
        }

        override func layout() {
            let wasSuppressing = suppressScrollEvents
            suppressScrollEvents = true
            defer { suppressScrollEvents = wasSuppressing }
            super.layout()
            performWithoutNativeLayerActions {
                if scrollView.frame != bounds { scrollView.frame = bounds }
                restoreMacScrollPositionAfterLayout()
            }
        }
#endif

        func update(scroller: ScrollerRenderNode) {
            updateScrollEnabled(scroller.scrollEnabledX, scroller.scrollEnabledY)
            updateSnapPoints(x: scroller.snapPointsX, y: scroller.snapPointsY)
            updateContentSize(scroller.contentSize)
            // Full native-tree reconciliation carries cached scroll fields even when only
            // geometry changed. Apply those fields when the host is created; subsequent
            // explicit scroll patches are delivered directly through the host registry.
            if !hasAppliedInitialScrollPosition {
                hasAppliedInitialScrollPosition = true
                let scrollX = scroller.presentationScrollX.isFinite ? scroller.presentationScrollX : scroller.scrollX
                let scrollY = scroller.presentationScrollY.isFinite ? scroller.presentationScrollY : scroller.scrollY
                updateScrollPosition(CGPoint(x: scrollX, y: scrollY))
            }
#if os(iOS) || os(tvOS) || os(watchOS)
            scrollView.clipsToBounds = scroller.clipContent
            scrollView.layer.cornerRadius = scroller.clipContent ? scroller.borderRadius : 0
            scrollView.layer.masksToBounds = scroller.clipContent
#elseif os(macOS)
            scrollView.contentView.copiesOnScroll = false
            scrollView.layer?.cornerRadius = scroller.clipContent ? scroller.borderRadius : 0
            scrollView.layer?.masksToBounds = scroller.clipContent
            scrollView.contentView.layer?.masksToBounds = scroller.clipContent
#endif
        }

        func updatePositiveClip(paths: [CGPath], size: CGSize) {
            inputPositiveClipPaths = paths
            let signature = clipPathSignature(paths, size: size)
            guard appliedPositiveClipSignature != signature else {
                return
            }
            appliedPositiveClipSignature = signature
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            guard !paths.isEmpty else {
#if os(iOS) || os(tvOS) || os(watchOS)
                scrollView.layer.mask = nil
#elseif os(macOS)
                scrollView.layer?.mask = nil
                scrollView.contentView.layer?.mask = nil
#endif
                CATransaction.commit()
                return
            }

            positiveClipMaskLayer.frame = CGRect(origin: .zero, size: size)
            let scale = currentNativeMaskScale()
            positiveClipMaskLayer.contentsScale = scale
            positiveClipMaskLayer.rasterizationScale = scale
            if paths.count == 1, let path = paths.first {
                positiveClipMaskLayer.path = path
                positiveClipMaskLayer.fillColor = platformColor(.white).cgColor
                positiveClipMaskLayer.contents = nil
                positiveClipMaskLayer.contentsGravity = .resize
#if os(iOS) || os(tvOS) || os(watchOS)
                scrollView.layer.mask = positiveClipMaskLayer
#elseif os(macOS)
                scrollView.layer?.mask = positiveClipMaskLayer
                scrollView.contentView.layer?.mask = nil
#endif
            } else {
                if let image = rasterizedPositiveClipMaskImage(paths: paths, size: size, scale: scale) {
                    positiveClipMaskLayer.path = nil
                    positiveClipMaskLayer.fillColor = platformColor(.white).cgColor
                    positiveClipMaskLayer.contents = image
                    positiveClipMaskLayer.contentsScale = scale
                    positiveClipMaskLayer.contentsGravity = .resize
#if os(iOS) || os(tvOS) || os(watchOS)
                    scrollView.layer.mask = positiveClipMaskLayer
#elseif os(macOS)
                    scrollView.layer?.mask = positiveClipMaskLayer
                    scrollView.contentView.layer?.mask = nil
#endif
                }
            }
            CATransaction.commit()
        }

        func updateNativeMask(_ mask: ResolvedNativeMask?) {
            pointerMask = mask
            guard let mask else {
                NativeMaskDebug.log("scroller clear id=\(scrollerId)")
                applyScrollerMaskOpacityMultiplier(1.0)
                let hadAppliedMask = appliedMaskSignature != nil || currentNativeMaskLayer != nil
                guard hadAppliedMask else {
                    return
                }
                CATransaction.begin()
                CATransaction.setDisableActions(true)
                backingLayer.mask = nil
                CATransaction.commit()
                appliedMaskSignature = nil
                appliedMaskSize = .zero
                currentNativeMaskLayer = nil
                return
            }

            let splitMask = splitNativeMaskFullCoverageAttenuation(mask)
            NativeMaskDebug.log(
                "scroller request id=\(scrollerId) sig=\(mask.signature) holes=\(mask.holes.count) "
                    + "multiplier=\(splitMask.opacityMultiplier) residual=\(splitMask.residualMask?.holes.count ?? 0)"
            )
            applyScrollerMaskOpacityMultiplier(splitMask.opacityMultiplier)
            guard let mask = splitMask.residualMask else {
                let hadAppliedMask = appliedMaskSignature != nil || currentNativeMaskLayer != nil
                guard hadAppliedMask else {
                    return
                }
                CATransaction.begin()
                CATransaction.setDisableActions(true)
                backingLayer.mask = nil
                CATransaction.commit()
                appliedMaskSignature = nil
                appliedMaskSize = .zero
                currentNativeMaskLayer = nil
                return
            }

            if appliedMaskSignature == mask.signature && appliedMaskSize == mask.size {
                return
            }
            let payload = rasterPayload(from: mask)
            let scale = currentNativeMaskScale()
            guard let image = cachedRasterizedMaskImage(payload: payload, scale: scale) else {
                return
            }
            applyNativeMaskImage(image, payload: payload, scale: scale)
        }

        private func applyNativeMaskImage(
            _ image: CGImage,
            payload: RasterizedNativeMaskPayload,
            scale: CGFloat
        ) {
            let maskLayer = CALayer()
            maskLayer.frame = CGRect(origin: .zero, size: payload.size)
            maskLayer.contents = image
            maskLayer.contentsScale = scale
            maskLayer.contentsGravity = .resize

            CATransaction.begin()
            CATransaction.setDisableActions(true)
            backingLayer.mask = maskLayer
            backingLayer.rasterizationScale = scale
            CATransaction.commit()

            appliedMaskSignature = payload.signature
            appliedMaskSize = payload.size
            currentNativeMaskLayer = maskLayer
        }

        private func updateSnapPoints(x: [CGFloat], y: [CGFloat]) {
            if appliedSnapPointsX != x {
                appliedSnapPointsX = x
            }
            if appliedSnapPointsY != y {
                appliedSnapPointsY = y
            }
#if os(macOS)
            updateMacScrollElasticity()
#endif
        }

        private func nearestSnapPoint(
            to value: CGFloat,
            points: [CGFloat],
            maxOffset: CGFloat
        ) -> CGFloat {
            guard !points.isEmpty else {
                return min(max(0, value), maxOffset)
            }
            var best = min(max(0, points[0]), maxOffset)
            var bestDistance = abs(best - value)
            for point in points.dropFirst() {
                let clamped = min(max(0, point), maxOffset)
                let distance = abs(clamped - value)
                if distance < bestDistance {
                    best = clamped
                    bestDistance = distance
                }
            }
            return best
        }

        private func snappedScrollPosition(_ position: CGPoint) -> CGPoint {
            let viewportSize: CGSize
#if os(iOS) || os(tvOS) || os(watchOS)
            viewportSize = scrollView.bounds.size
#elseif os(macOS)
            viewportSize = scrollView.contentView.bounds.size
#endif
            let maxX = max(0, appliedContentSize.width - viewportSize.width)
            let maxY = max(0, appliedContentSize.height - viewportSize.height)
            let x = appliedSnapPointsX.isEmpty
                ? min(max(0, position.x), maxX)
                : nearestSnapPoint(to: position.x, points: appliedSnapPointsX, maxOffset: maxX)
            let y = appliedSnapPointsY.isEmpty
                ? min(max(0, position.y), maxY)
                : nearestSnapPoint(to: position.y, points: appliedSnapPointsY, maxOffset: maxY)
            return CGPoint(x: x, y: y)
        }

        private func updateContentSize(_ size: CGSize) {
            let safeSize = CGSize(width: max(0, size.width), height: max(0, size.height))
            guard safeSize != appliedContentSize else {
                return
            }
            appliedContentSize = safeSize
            // Both platforms may synchronously clamp the offset while geometry changes.
            // Keep the requested position until the matching content/viewport arrives;
            // these notifications are layout effects, not native scrolling input.
            let wasSuppressing = suppressScrollEvents
            suppressScrollEvents = true
            defer { suppressScrollEvents = wasSuppressing }
            let rect = CGRect(origin: .zero, size: safeSize)
            innerContentView.frame = rect
            canvasHostViewInternal.frame = rect
            contentHostViewInternal.frame = rect
#if os(iOS) || os(tvOS) || os(watchOS)
            // UIKit may clamp contentOffset and synchronously call the delegate when contentSize
            // shrinks. Keep that layout side effect from replacing the user's logical position;
            // later content growth can then restore the position without Router involvement.
            let preservedScrollPosition = appliedScrollPosition
            scrollView.contentSize = safeSize
            let maxX = max(0, safeSize.width - scrollView.bounds.width)
            let maxY = max(0, safeSize.height - scrollView.bounds.height)
            let target = CGPoint(
                x: min(max(0, preservedScrollPosition.x), maxX),
                y: min(max(0, preservedScrollPosition.y), maxY)
            )
            if shouldApplyScrollPosition(target, current: scrollView.contentOffset) {
                scrollView.setContentOffset(target, animated: false)
            }
#elseif os(macOS)
            if scrollView.documentView !== innerContentView {
                scrollView.documentView = innerContentView
            }
            restoreMacScrollPositionAfterLayout()
#endif
        }

        private func updateScrollEnabled(_ enableX: Bool, _ enableY: Bool) {
            guard enableX != appliedScrollEnabledX || enableY != appliedScrollEnabledY else {
                return
            }
            appliedScrollEnabledX = enableX
            appliedScrollEnabledY = enableY
#if os(iOS) || os(tvOS) || os(watchOS)
            scrollView.isScrollEnabled = enableX || enableY
            scrollView.alwaysBounceHorizontal = enableX
            scrollView.alwaysBounceVertical = enableY
#elseif os(macOS)
            scrollView.scrollEnabledX = enableX
            scrollView.scrollEnabledY = enableY
            updateMacScrollElasticity()
            restoreMacScrollPositionAfterLayout()
#endif
        }

#if os(macOS)
        private func dispatchMacPointerInterrupt(_ type: String, event: NSEvent) {
            let point = nativeState.dispatcher.convertWindowPoint(
                event.locationInWindow,
                in: event.window ?? window
            )
                ?? convert(event.locationInWindow, from: nil)
            dispatchPointerMouseInterrupt(type: type, x: Double(point.x), y: Double(point.y),
                                          modifiers: event.modifierFlags.paxModifiers,
                                          dispatcher: nativeState.dispatcher)
        }

        private func setMacClipOrigin(_ origin: CGPoint) {
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            scrollView.contentView.setBoundsOrigin(origin)
            scrollView.reflectScrolledClipView(scrollView.contentView)
            CATransaction.commit()
        }

        private func updateMacScrollElasticity() {
            let enableX = appliedScrollEnabledX == true
            let enableY = appliedScrollEnabledY == true
            scrollView.horizontalScrollElasticity = enableX && appliedSnapPointsX.isEmpty
                ? .automatic
                : .none
            scrollView.verticalScrollElasticity = enableY && appliedSnapPointsY.isEmpty
                ? .automatic
                : .none
        }

        private func cancelMacSnap() {
            pendingSnapWorkItem?.cancel()
            pendingSnapWorkItem = nil
            macSnapTimer?.invalidate()
            macSnapTimer = nil
        }

        private func beginMacUserScroll() {
            cancelMacSnap()
            macScrollSequence &+= 1
            if isMacSnapActive {
                scrollView.contentView.layer?.removeAllAnimations()
            }
            suppressScrollEvents = false
            isMacSnapActive = false
        }

        private func scheduleMacSnap(delay: TimeInterval? = nil) {
            guard !appliedSnapPointsX.isEmpty || !appliedSnapPointsY.isEmpty else {
                return
            }
            guard !isLiveScrolling else {
                return
            }
            guard !isMacSnapActive else {
                return
            }
            cancelMacSnap()
            let quietDelay = delay ?? macSnapQuietDelay
            let scheduledSequence = macScrollSequence
            let workItem = DispatchWorkItem { [weak self] in
                guard let self else { return }
                guard scheduledSequence == self.macScrollSequence else {
                    return
                }
                let elapsed = Date().timeIntervalSinceReferenceDate - self.lastNativeScrollTime
                guard elapsed >= quietDelay else {
                    self.scheduleMacSnap(delay: quietDelay - elapsed)
                    return
                }
                self.snapMacScrollPosition(animated: true)
            }
            pendingSnapWorkItem = workItem
            DispatchQueue.main.asyncAfter(deadline: .now() + quietDelay, execute: workItem)
        }

        private func snapMacScrollPosition(animated: Bool) {
            guard !appliedSnapPointsX.isEmpty || !appliedSnapPointsY.isEmpty else {
                return
            }
            guard !isMacSnapActive else {
                return
            }
            let current = scrollView.contentView.bounds.origin
            let target = snappedScrollPosition(current)
            guard shouldApplyScrollPosition(target, current: current) else {
                return
            }

            cancelMacSnap()
            let distance = hypot(target.x - current.x, target.y - current.y)
            appliedScrollPosition = target
            isMacSnapActive = true
            suppressScrollEvents = false
            macSnapStartPosition = current
            macSnapTargetPosition = target

            if !animated || distance <= 0.5 {
                setMacClipOrigin(target)
                finishMacSnap()
                return
            }

            macSnapDuration = min(max(Double(distance / 2400.0), 0.14), 0.34)
            macSnapStartTime = CACurrentMediaTime()
            let timer = Timer(timeInterval: 1.0 / 60.0, repeats: true) { [weak self] timer in
                self?.stepMacSnapAnimation(timer)
            }
            macSnapTimer = timer
            RunLoop.main.add(timer, forMode: .common)
        }

        private func stepMacSnapAnimation(_ timer: Timer) {
            guard isMacSnapActive else {
                timer.invalidate()
                if macSnapTimer === timer {
                    macSnapTimer = nil
                }
                return
            }
            let elapsed = CACurrentMediaTime() - macSnapStartTime
            let rawProgress = macSnapDuration <= 0 ? 1 : min(max(elapsed / macSnapDuration, 0), 1)
            let easedProgress = 1 - pow(1 - rawProgress, 3)
            let next = CGPoint(
                x: macSnapStartPosition.x
                    + (macSnapTargetPosition.x - macSnapStartPosition.x) * easedProgress,
                y: macSnapStartPosition.y
                    + (macSnapTargetPosition.y - macSnapStartPosition.y) * easedProgress
            )
            setMacClipOrigin(next)
            if rawProgress >= 1 {
                finishMacSnap()
            }
        }

        private func finishMacSnap() {
            macSnapTimer?.invalidate()
            macSnapTimer = nil
            let target = macSnapTargetPosition
            if shouldApplyScrollPosition(target, current: scrollView.contentView.bounds.origin) {
                setMacClipOrigin(target)
            }
            isMacSnapActive = false
            let now = Date().timeIntervalSinceReferenceDate
            lastNativeScrollTime = now
            appliedScrollPosition = target
            dispatchScrollbarChange(
                id: scrollerId,
                scrollX: Double(target.x),
                scrollY: Double(target.y),
                presentationScrollX: Double(target.x),
                presentationScrollY: Double(target.y),
                dispatcher: nativeState.dispatcher
            )
        }

        private func restoreMacScrollPositionAfterLayout() {
            let viewportSize = scrollView.contentView.bounds.size
            let maxX = max(0, appliedContentSize.width - viewportSize.width)
            let maxY = max(0, appliedContentSize.height - viewportSize.height)
            let current = scrollView.contentView.bounds.origin
            let clamped = NSPoint(
                x: min(max(0, appliedScrollPosition.x), maxX),
                y: min(max(0, appliedScrollPosition.y), maxY)
            )
            guard shouldApplyScrollPosition(clamped, current: current) else {
                return
            }
            let wasSuppressing = suppressScrollEvents
            suppressScrollEvents = true
            defer { suppressScrollEvents = wasSuppressing }
            setMacClipOrigin(clamped)
        }
#endif

        private func updateScrollPosition(_ position: CGPoint) {
            appliedScrollPosition = position
#if os(iOS) || os(tvOS) || os(watchOS)
            guard shouldApplyScrollPosition(position, current: scrollView.contentOffset) else {
                return
            }
            if isProgrammaticSnapAnimating {
                return
            }
            if scrollView.isTracking || scrollView.isDragging || scrollView.isDecelerating {
                return
            }
            suppressScrollEvents = true
            scrollView.setContentOffset(position, animated: false)
            suppressScrollEvents = false
#elseif os(macOS)
            let viewportSize = scrollView.contentView.bounds.size
            let target = NSPoint(
                x: min(max(0, position.x), max(0, appliedContentSize.width - viewportSize.width)),
                y: min(max(0, position.y), max(0, appliedContentSize.height - viewportSize.height))
            )
            guard shouldApplyScrollPosition(target, current: scrollView.contentView.bounds.origin) else {
                return
            }
            if Date().timeIntervalSinceReferenceDate - lastNativeScrollTime < macSnapQuietDelay {
                return
            }
            if isMacSnapActive {
                return
            }
            suppressScrollEvents = true
            setMacClipOrigin(target)
            suppressScrollEvents = false
#endif
        }

        private func shouldApplyScrollPosition(_ target: CGPoint, current: CGPoint) -> Bool {
            abs(target.x - current.x) > 0.5 || abs(target.y - current.y) > 0.5
        }

#if os(iOS) || os(tvOS) || os(watchOS)
        private func cancelIOSSnap() {
            iosSnapGeneration &+= 1
            iosSnapDisplayLink?.invalidate()
            iosSnapDisplayLink = nil
            isProgrammaticSnapAnimating = false
            suppressScrollEvents = false
        }

        private func snapIOSScrollPosition(to target: CGPoint, animated: Bool) {
            guard !appliedSnapPointsX.isEmpty || !appliedSnapPointsY.isEmpty else {
                isProgrammaticSnapAnimating = false
                return
            }
            let current = scrollView.contentOffset
            guard shouldApplyScrollPosition(target, current: current) else {
                isProgrammaticSnapAnimating = false
                suppressScrollEvents = false
                return
            }
            iosSnapDisplayLink?.invalidate()
            isProgrammaticSnapAnimating = true
            suppressScrollEvents = false
            iosSnapGeneration &+= 1
            iosSnapStartPosition = current
            iosSnapTargetPosition = target
            if !animated {
                scrollView.contentOffset = target
                finishIOSSnap()
                return
            }
            let distance = hypot(target.x - current.x, target.y - current.y)
            iosSnapDuration = min(max(Double(distance / 2200.0), 0.16), 0.42)
            iosSnapStartTime = CACurrentMediaTime()
            let displayLink = CADisplayLink(target: self, selector: #selector(stepIOSSnapAnimation(_:)))
            iosSnapDisplayLink = displayLink
            displayLink.add(to: .main, forMode: .common)
        }

        @objc private func stepIOSSnapAnimation(_ displayLink: CADisplayLink) {
            guard isProgrammaticSnapAnimating else {
                displayLink.invalidate()
                if iosSnapDisplayLink === displayLink {
                    iosSnapDisplayLink = nil
                }
                return
            }
            let elapsed = CACurrentMediaTime() - iosSnapStartTime
            let rawProgress = iosSnapDuration <= 0 ? 1 : min(max(elapsed / iosSnapDuration, 0), 1)
            let easedProgress = 1 - pow(1 - rawProgress, 3)
            let next = CGPoint(
                x: iosSnapStartPosition.x
                    + (iosSnapTargetPosition.x - iosSnapStartPosition.x) * easedProgress,
                y: iosSnapStartPosition.y
                    + (iosSnapTargetPosition.y - iosSnapStartPosition.y) * easedProgress
            )
            scrollView.contentOffset = next
            if rawProgress >= 1 {
                finishIOSSnap()
            }
        }

        private func finishIOSSnap() {
            iosSnapDisplayLink?.invalidate()
            iosSnapDisplayLink = nil
            let target = iosSnapTargetPosition
            if shouldApplyScrollPosition(target, current: scrollView.contentOffset) {
                scrollView.contentOffset = target
            }
            appliedScrollPosition = target
            suppressScrollEvents = false
            isProgrammaticSnapAnimating = false
            dispatchScrollbarChange(
                id: scrollerId,
                scrollX: Double(target.x),
                scrollY: Double(target.y),
                presentationScrollX: Double(target.x),
                presentationScrollY: Double(target.y),
                dispatcher: nativeState.dispatcher
            )
        }

        func scrollViewWillBeginDragging(_ scrollView: UIScrollView) {
            self.scrollView.markScrollGestureRecognized()
            cancelIOSSnap()
            pendingIOSSnapTarget = nil
            scrollView.layer.removeAllAnimations()
        }

        func scrollViewWillEndDragging(
            _ scrollView: UIScrollView,
            withVelocity velocity: CGPoint,
            targetContentOffset: UnsafeMutablePointer<CGPoint>
        ) {
            guard !appliedSnapPointsX.isEmpty || !appliedSnapPointsY.isEmpty else {
                return
            }
            let projected = targetContentOffset.pointee
            pendingIOSSnapTarget = snappedScrollPosition(projected)
            isProgrammaticSnapAnimating = true
            // We drive the snap animation ourselves instead of mutating the target
            // to the snap point, because UIKit occasionally applies that mutation
            // as a one-frame jump for low-velocity releases.
            targetContentOffset.pointee = scrollView.contentOffset
        }

        func scrollViewDidEndDragging(_ scrollView: UIScrollView, willDecelerate decelerate: Bool) {
            if let target = pendingIOSSnapTarget {
                pendingIOSSnapTarget = nil
                DispatchQueue.main.async { [weak self] in
                    self?.snapIOSScrollPosition(to: target, animated: true)
                }
            }
        }

        func scrollViewDidEndScrollingAnimation(_ scrollView: UIScrollView) {
            isProgrammaticSnapAnimating = false
            suppressScrollEvents = false
        }

        func scrollViewDidScroll(_ scrollView: UIScrollView) {
            guard !suppressScrollEvents else {
                return
            }
            let offset = scrollView.contentOffset
            appliedScrollPosition = offset
            dispatchScrollbarChange(
                id: scrollerId,
                scrollX: Double(offset.x),
                scrollY: Double(offset.y),
                presentationScrollX: Double(offset.x),
                presentationScrollY: Double(offset.y),
                dispatcher: nativeState.dispatcher
            )
        }
#elseif os(macOS)
        private func handleScroll() {
            let origin = scrollView.contentView.bounds.origin
            let previousOrigin = lastMacClipOrigin
            lastMacClipOrigin = origin
            // AppKit also posts bounds changes for viewport resizing. Only actual
            // movement outside our geometry/programmatic updates belongs to input.
            // SwiftUI attachment can realign backing pixels before the first layout;
            // an empty viewport cannot receive scrolling input yet.
            guard hasAppliedInitialScrollPosition,
                  !scrollView.contentView.bounds.isEmpty,
                  !suppressScrollEvents, origin != previousOrigin else {
                return
            }
            let now = Date().timeIntervalSinceReferenceDate
            appliedScrollPosition = origin
            if !isMacSnapActive {
                lastNativeScrollTime = now
                macScrollSequence &+= 1
            }
            dispatchScrollbarChange(
                id: scrollerId,
                scrollX: Double(origin.x),
                scrollY: Double(origin.y),
                presentationScrollX: Double(origin.x),
                presentationScrollY: Double(origin.y),
                dispatcher: nativeState.dispatcher
            )
            if hasNativeSnapPoints && !isMacSnapActive && !isLiveScrolling {
                scheduleMacSnap(delay: macSnapQuietDelay)
            }
        }
#endif
    }

    private final class NativeSceneHostView: PlatformContainerView {
#if os(macOS)
        private final class InlineGuestView: NSView {
            private var maskSignature: UInt64?
            private var maskScale: CGFloat = 0
            private var maskSize = CGSize.zero
            private var pointerMask: ResolvedNativeMask?
            override var isFlipped: Bool { true }

            func updateMask(_ mask: ResolvedNativeMask?) {
                let scale = window?.backingScaleFactor ?? 1
                guard maskSignature != mask?.signature || maskSize != bounds.size || maskScale != scale else { return }
                pointerMask = mask
                maskSignature = mask?.signature
                maskSize = bounds.size
                maskScale = scale
                guard let mask, let image = cachedRasterizedMaskImage(payload: rasterPayload(from: mask), scale: scale) else {
                    layer?.mask = nil
                    return
                }
                let applied = CALayer()
                applied.frame = CGRect(origin: .zero, size: mask.size)
                applied.contents = image
                applied.contentsScale = scale
                applied.contentsGravity = .resize
                layer?.mask = applied
            }

            override func hitTest(_ point: NSPoint) -> NSView? {
                if nativeMaskOccludesPoint(pointerMask, point: convert(point, from: superview)) { return nil }
                return super.hitTest(point)
            }
        }

        private var inlineSessions: [PaxNodeId: (name: String, view: InlineGuestView, close: () -> Void)] = [:]

        private func updateInlineSession(_ name: String, id: PaxNodeId, view: NSView) {
            if inlineSessions[id]?.name != name {
                inlineSessions.removeValue(forKey: id)?.close()
                guard !name.isEmpty else { return }
                let guest = InlineGuestView(frame: view.bounds)
                guest.autoresizingMask = [.width, .height]
                guest.wantsLayer = true
                view.addSubview(guest)
                guard let close = nativeState.mountInlineSession?(name, guest) else {
                    guest.removeFromSuperview()
                    return
                }
                inlineSessions[id] = (name, guest, { close(); guest.removeFromSuperview() })
            }
            if let guest = inlineSessions[id]?.view {
                // Pax containers position their children explicitly and disable AppKit autoresizing.
                if guest.frame != view.bounds { guest.frame = view.bounds }
                guest.updateMask(nativeState.masks[id])
            }
        }
#endif
        private var frameViews: [PaxNodeId: PlatformContainerView] = [:]
        private var leafViews: [PaxNodeId: PlatformMaskedLeafView] = [:]
        private var scrollerViews: [PaxNodeId: PlatformScrollerView] = [:]
        private var generation: UInt64?
        private var leafPlacements: [PaxNodeId: (parent: PaxNodeId?, z: Int)] = [:]
#if os(macOS)
        private var leafParents: [PaxNodeId: NSView] = [:]
        private var pinnedColdLeaves: Set<PaxNodeId> = []

        private var focusedControl: NSView? {
            guard let responder = window?.firstResponder as? NSView else { return nil }
            // AppKit can host a field editor outside its owning control's subtree.
            let owner = (responder as? PaxProjectedTextView)?.projectionFocusOwner ?? responder
            guard owner.isDescendant(of: self), owner.paxDispatcher === nativeState.dispatcher else { return nil }
            return owner
        }

        private func restoreCanvasFocusIfRemoved(_ control: NSView?) {
            guard let control, control.window == nil, let window else { return }
            // Let a replacement control's focusOnMount request run first.
            DispatchQueue.main.async { [weak self, weak window] in
                guard let self, let window, self.window === window,
                      window.firstResponder == nil || window.firstResponder === window else { return }
                self.nativeState.dispatcher.requestKeyboardFocus?()
            }
        }

        private func updateResidency(_ view: PlatformMaskedLeafView, item: NativeRenderItem) {
            let cold = nativeState.culling.cold.contains(item.id)
                && !nativeState.culling.accessibilityActive
            if cold && view.canDetach(item: item) {
                view.removeFromSuperview()
                pinnedColdLeaves.remove(item.id)
            } else {
                if cold && view.hasActiveNativeInteraction { pinnedColdLeaves.insert(item.id) }
                else { pinnedColdLeaves.remove(item.id) }
                guard let parent = leafParents[item.id], view.superview !== parent else { return }
                // Only leaf-only islands are culled. Preserve subview order as
                // well as layer zPosition when a retained leaf is reattached.
                let next = parent.subviews.compactMap { $0 as? PlatformMaskedLeafView }
                    .first { $0.siblingOrder > view.siblingOrder }
                parent.addSubview(view, positioned: next == nil ? .above : .below, relativeTo: next)
            }
        }
#endif

#if os(macOS)
        private var sceneObserver: NSObjectProtocol?

        init(frame: CGRect, state: PaxNativeHostState) {
            super.init(frame: frame)
            nativeState = state
            // Publish native patches in the same frame as the GPU scene.
            sceneObserver = NotificationCenter.default.addObserver(
                forName: NativeSceneInvalidation.didInvalidate, object: nil, queue: nil
            ) { [weak self] notification in
                guard let self, notification.object as? NativeSceneInvalidation === self.nativeState.invalidation else { return }
                self.update(scene: NativeRenderingLayer(state: self.nativeState), generation: self.nativeState.invalidation.generation)
            }
        }

        deinit {
            for session in inlineSessions.values { session.close() }
            if let sceneObserver { NotificationCenter.default.removeObserver(sceneObserver) }
        }

        required init?(coder: NSCoder) {
            fatalError("init(coder:) has not been implemented")
        }
#endif

#if os(iOS) || os(tvOS) || os(watchOS)
        private var sceneObserver: NSObjectProtocol?
        private var appliedGeneration: UInt64?

        override init(frame: CGRect) {
            super.init(frame: frame)
            autoresizingMask = NativeRenderingLayer.fillAutoresizingMask()
            // Publish the native tree in the engine's frame transaction. Waiting for
            // SwiftUI's next update can put text and Metal artwork in different frames.
            sceneObserver = NotificationCenter.default.addObserver(
                forName: NativeSceneInvalidation.didInvalidate, object: nil, queue: nil
            ) { [weak self] _ in
                self?.updateCurrentScene()
            }
        }

        deinit {
            if let sceneObserver {
                NotificationCenter.default.removeObserver(sceneObserver)
            }
        }

        func updateCurrentScene() {
            let generation = NativeSceneInvalidation.singleton.generation
            guard appliedGeneration != generation else { return }
            appliedGeneration = generation
            update(scene: NativeRenderingLayer(), generation: generation)
        }

        required init?(coder: NSCoder) {
            fatalError("init(coder:) has not been implemented")
        }

        override func didMoveToSuperview() {
            super.didMoveToSuperview()
            syncToSuperviewBoundsIfNeeded()
        }

        override func layoutSubviews() {
            super.layoutSubviews()
            syncToSuperviewBoundsIfNeeded()
        }

        private func syncToSuperviewBoundsIfNeeded() {
            guard let superview else {
                return
            }
            let targetBounds = superview.bounds
            let targetFrame = CGRect(origin: .zero, size: targetBounds.size)
            if frame != targetFrame {
                frame = targetFrame
            }
            if bounds.size != targetBounds.size {
                bounds = CGRect(origin: .zero, size: targetBounds.size)
            }
        }
#endif

        func update(scene: NativeRenderingLayer, generation: UInt64) {
            guard self.generation != generation else { return }
#if os(iOS) || os(tvOS) || os(watchOS)
            syncToSuperviewBoundsIfNeeded()
#endif
            let changes = scene.nativeSceneInvalidation.changes(since: self.generation)
            var items: [NativeRenderItem] = []
            var rebuild = changes.rebuild
            if !rebuild {
                var changedIds = changes.ids
#if os(macOS)
                // Focus/selection can change without a runtime model patch.
                // Reconsider just the pinned cold set on the next scene update.
                changedIds.formUnion(pinnedColdLeaves)
#endif
                for id in changedIds {
                    // Container changes can affect inherited clips and local transforms.
                    // Reconcile their hierarchy until those dependencies have a branch journal.
                    guard let item = scene.item(for: id),
                          let placement = leafPlacements[id],
                          placement.parent == item.parentFrame,
                          placement.z == item.zIndex,
                          item.kind.liquidGlass == nil,
                          leafViews[id] != nil else {
                        rebuild = true
                        break
                    }
                    items.append(item)
                }
            }
            performWithoutNativeLayerActions {
                if rebuild {
                    scene.nativeSceneInvalidation.fullReconciliations &+= 1
                    var activeFrames = Set<PaxNodeId>()
                    var activeLeaves = Set<PaxNodeId>()
                    var activeScrollers = Set<PaxNodeId>()
                    leafPlacements.removeAll(keepingCapacity: true)
#if os(macOS)
                    let previousFocus = focusedControl
                    leafParents.removeAll(keepingCapacity: true)
                    pinnedColdLeaves.removeAll(keepingCapacity: true)
#endif
                    sync(
                        nodes: scene.buildRenderTree(),
                        parentView: self,
                        activeFrames: &activeFrames,
                        activeLeaves: &activeLeaves,
                        activeScrollers: &activeScrollers,
                        positiveClipPaths: []
                    )
                    pruneInactiveNodes(
                        activeFrames: activeFrames,
                        activeLeaves: activeLeaves,
                        activeScrollers: activeScrollers
                    )
#if os(macOS)
                    restoreCanvasFocusIfRemoved(previousFocus)
#endif
                } else {
                    for item in items {
                        guard let view = leafViews[item.id] else { continue }
                        view.applyGeometry(size: item.size, localTransform: item.localTransform,
                                           projection: item.localProjection,
                                           zIndex: item.zIndex, opacity: item.opacity)
                        view.update(item: item)
#if os(macOS)
                        updateResidency(view, item: item)
#endif
                        scene.nativeSceneInvalidation.leafUpdates &+= 1
                    }
                }
            }
            self.generation = generation
        }

        private func containsScroller(_ nodes: [NativeRenderNode]) -> Bool {
            nodes.contains { node in
                switch node {
                case .scroller:
                    return true
                case .frame(let frame):
                    return containsScroller(frame.children)
                case .item:
                    return false
                }
            }
        }

        private func glassContainerSpacing(for nodes: [NativeRenderNode]) -> CGFloat? {
            var maxSpacing: Double?
            for node in nodes {
                guard case .item(let item) = node,
                      let spacing = item.kind.liquidGlass?.spacing else {
                    continue
                }
                maxSpacing = max(maxSpacing ?? spacing, spacing)
            }
            return maxSpacing.map { CGFloat($0) }
        }

        private func sync(
            nodes: [NativeRenderNode],
            parentView: PlatformContainerView,
            activeFrames: inout Set<PaxNodeId>,
            activeLeaves: inout Set<PaxNodeId>,
            activeScrollers: inout Set<PaxNodeId>,
            positiveClipPaths: [CGPath]
        ) {
            parentView.applyGlassContainerSpacing(glassContainerSpacing(for: nodes))
            let parentContentView = parentView.childHostView
            var orderedChildViews: [PlatformBaseView] = []
            for (siblingOrder, node) in nodes.enumerated() {
                switch node {
                case .frame(let frame):
                    let inheritedFrameClips = transformedClipPaths(
                        positiveClipPaths,
                        by: safeInverseTransform(frame.localTransform),
                        projection: frame.localProjection.map { $0.inverse() ?? .collapsed }
                    )
                    var childClipPaths = inheritedFrameClips
                    activeFrames.insert(frame.id)
                    let frameView = frameViews[frame.id] ?? {
                        let view = PlatformContainerView(frame: .zero)
                        view.nativeState = nativeState
                        frameViews[frame.id] = view
                        return view
                    }()
                    NativeRenderingLayer.attachPlatformSubview(frameView, to: parentContentView)
                    orderedChildViews.append(frameView)
                    frameView.applyGeometry(
                        size: frame.size,
                        localTransform: frame.localTransform,
                        projection: frame.localProjection,
                        zIndex: frame.zIndex,
                        opacity: frame.opacity
                    )
#if os(macOS)
                    if !frame.inlineSession.isEmpty {
                        let hidden = frame.opacity <= 0
                        if (hidden && !frameView.isHidden) || (frame.inputPassthrough && !frameView.inputPassthrough),
                           let responder = frameView.window?.firstResponder as? NSView,
                           responder.isDescendant(of: frameView) {
                            frameView.window?.makeFirstResponder(nil)
                        }
                        frameView.isHidden = hidden
                        frameView.inputPassthrough = frame.inputPassthrough
                    }
                    updateInlineSession(frame.inlineSession, id: frame.id, view: frameView)
#endif
                    let clipPathForContainer = containsScroller(frame.children) ? nil : frame.clipPath
                    frameView.applyClip(
                        path: clipPathForContainer,
                        signature: clipPathForContainer == nil ? frame.clipSignature ^ 0x5F3759DF : frame.clipSignature,
                        borderRadius: frame.borderRadius,
                        clipContent: frame.clipContent
                    )
                    if let clipPath = frame.clipPath {
                        childClipPaths.append(clipPath)
                    }
                    sync(
                        nodes: frame.children,
                        parentView: frameView,
                        activeFrames: &activeFrames,
                        activeLeaves: &activeLeaves,
                        activeScrollers: &activeScrollers,
                        positiveClipPaths: childClipPaths
                    )
                case .scroller(let scroller):
                    let scrollerClipPaths = transformedClipPaths(
                        positiveClipPaths,
                        by: safeInverseTransform(scroller.localTransform),
                        projection: scroller.localProjection.map { $0.inverse() ?? .collapsed }
                    )
                    activeScrollers.insert(scroller.id)
                    let scrollerView = scrollerViews[scroller.id] ?? {
                        let view = PlatformScrollerView(id: scroller.id, state: nativeState)
                        scrollerViews[scroller.id] = view
                        return view
                    }()
                    NativeRenderingLayer.attachPlatformSubview(scrollerView, to: parentContentView)
                    orderedChildViews.append(scrollerView)
                    scrollerView.applyGeometry(
                        size: scroller.size,
                        localTransform: scroller.localTransform,
                        projection: scroller.localProjection,
                        zIndex: scroller.zIndex,
                        opacity: scroller.opacity
                    )
                    scrollerView.updatePositiveClip(paths: scrollerClipPaths, size: scroller.size)
                    if scroller.mask == nil {
                        scrollerView.applyClip(
                            path: nil,
                            signature: scroller.clipSignature,
                            borderRadius: scroller.borderRadius,
                            clipContent: scroller.clipContent
                        )
                    }
                    scrollerView.updateNativeMask(scroller.mask)
                    scrollerView.update(scroller: scroller)
                    sync(
                        nodes: scroller.children,
                        parentView: scrollerView.contentHostView,
                        activeFrames: &activeFrames,
                        activeLeaves: &activeLeaves,
                        activeScrollers: &activeScrollers,
                        positiveClipPaths: []
                    )
                case .item(let item):
                    activeLeaves.insert(item.id)
                    leafPlacements[item.id] = (item.parentFrame, item.zIndex)
                    let leafView = leafViews[item.id] ?? {
                        let view = PlatformMaskedLeafView(frame: .zero)
                        view.nativeState = nativeState
                        leafViews[item.id] = view
                        return view
                    }()
                    NativeRenderingLayer.attachPlatformSubview(leafView, to: parentContentView)
                    orderedChildViews.append(leafView)
                    leafView.applyGeometry(
                        size: item.size,
                        localTransform: item.localTransform,
                        projection: item.localProjection,
                        zIndex: item.zIndex,
                        opacity: item.opacity
                    )
                    leafView.update(item: item)
#if os(macOS)
                    leafParents[item.id] = parentContentView
                    leafView.siblingOrder = siblingOrder
                    updateResidency(leafView, item: item)
                    if leafView.superview == nil { orderedChildViews.removeLast() }
#endif
                }
            }
            NativeRenderingLayer.orderPlatformSubviews(orderedChildViews, in: parentContentView)
        }

        private func pruneInactiveNodes(
            activeFrames: Set<PaxNodeId>,
            activeLeaves: Set<PaxNodeId>,
            activeScrollers: Set<PaxNodeId>
        ) {
            for (id, view) in frameViews where !activeFrames.contains(id) {
                view.removeFromSuperview()
                frameViews.removeValue(forKey: id)
#if os(macOS)
                inlineSessions.removeValue(forKey: id)?.close()
#endif
            }
            for (id, leafView) in leafViews where !activeLeaves.contains(id) {
                leafView.removeFromSuperview()
                leafViews.removeValue(forKey: id)
            }
            for (id, scrollerView) in scrollerViews where !activeScrollers.contains(id) {
                scrollerView.removeFromSuperview()
                scrollerViews.removeValue(forKey: id)
                nativeState.scrollers.unregister(id: id)
            }
        }
    }

#if os(iOS) || os(tvOS) || os(watchOS)
    private struct PlatformNativeSceneView: UIViewRepresentable {
        func makeUIView(context: Context) -> NativeSceneHostView {
            NativeSceneHostView(frame: .zero)
        }

        func updateUIView(_ view: NativeSceneHostView, context: Context) {
            // A deferred SwiftUI update must never reapply an older tree snapshot.
            view.updateCurrentScene()
        }
    }
#elseif os(macOS)
    private struct PlatformNativeSceneView: NSViewRepresentable {
        let scene: NativeRenderingLayer
        let generation: UInt64

        func makeNSView(context: Context) -> NativeSceneHostView {
            NativeSceneHostView(frame: .zero, state: scene.nativeState)
        }

        func updateNSView(_ view: NativeSceneHostView, context: Context) {
            view.update(scene: scene, generation: generation)
        }

        @available(macOS 13.0, *)
        func sizeThatFits(_ proposal: ProposedViewSize, nsView: NativeSceneHostView, context: Context) -> CGSize? {
            // Pax already lays out this scene in the viewport. Asking AppKit for
            // its intrinsic size walks every native descendant, including cold
            // scroll content, on each SwiftUI update.
            proposal.replacingUnspecifiedDimensions(by: .zero)
        }
    }
#endif

    private func clampOpacity(_ opacity: Double) -> Double {
        min(max(opacity, 0.0), 1.0)
    }

    private func sortedTextElements() -> [TextElement] {
        Array(textElements.elements.values)
            .sorted { lhs, rhs in
            if lhs.zIndex == rhs.zIndex {
                return lhs.id < rhs.id
            }
            return lhs.zIndex < rhs.zIndex
        }
    }

    private func sortedElements<T: NativePositionElement>(_ elements: [PaxNodeId: T]) -> [T] {
        Array(elements.values)
            .sorted { lhs, rhs in
            if lhs.zIndex == rhs.zIndex {
                return lhs.id < rhs.id
            }
            return lhs.zIndex < rhs.zIndex
        }
    }

    private func sortedRenderItems() -> [NativeRenderItem] {
        var items: [NativeRenderItem] = []

        items.append(contentsOf: sortedTextElements().map { element in
            textItem(for: element)
        })
        items.append(contentsOf: sortedElements(glassSurfaceElements.elements).map { element in
            glassSurfaceItem(for: element)
        })
        items.append(contentsOf: sortedElements(nativeImageElements.elements).map { element in
            nativeImageItem(for: element)
        })
        items.append(contentsOf: sortedElements(youtubeVideoElements.elements).map { element in
            youtubeVideoItem(for: element)
        })
        items.append(contentsOf: sortedElements(buttonElements.elements).map { element in
            buttonItem(for: element)
        })
        items.append(contentsOf: sortedElements(photoPickerElements.elements).map { element in
            photoPickerItem(for: element)
        })
        items.append(contentsOf: sortedElements(checkboxElements.elements).map { element in
            checkboxItem(for: element)
        })
        items.append(contentsOf: sortedElements(sliderElements.elements).map { element in
            sliderItem(for: element)
        })
        items.append(contentsOf: sortedElements(dropdownElements.elements).map { element in
            dropdownItem(for: element)
        })
        items.append(contentsOf: sortedElements(radioListElements.elements).map { element in
            radioListItem(for: element)
        })
        items.append(contentsOf: sortedElements(textboxElements.elements).map { element in
            textboxItem(for: element)
        })
        items.append(contentsOf: sortedElements(eventBlockerElements.elements).map { element in
            eventBlockerItem(for: element)
        })

        return items.sorted { lhs, rhs in
            if lhs.zIndex == rhs.zIndex {
                return lhs.id < rhs.id
            }
            return lhs.zIndex < rhs.zIndex
        }
    }

    private func renderItem(element: NativePositionElement, kind: NativeLeafKind) -> NativeRenderItem {
        let size = resolvedSize(element)
        return NativeRenderItem(
            id: element.id,
            zIndex: element.zIndex,
            parentFrame: element.parentFrame,
            localTransform: affineTransform(from: element.transform)
                .concatenating(safeInverse(parentFrameTransform(element.parentFrame))),
            localProjection: localProjection(element.transform, parent: element.parentFrame),
            size: size,
            opacity: clampOpacity(element.opacity),
            kind: kind,
            mask: nativeState.masks[element.id]
        )
    }

    private func renderTextItem(_ element: TextElement, width: CGFloat, height: CGFloat) -> NativeRenderItem {
        // Text can retain its affine Scroller-local pose while the host moves.
        // Native scene items use the immediate Frame's chart instead.
        let transform: [Float]
        if let owner = element.transformScroller {
            let world = affineTransform(from: element.transform)
                .concatenating(parentFrameTransform(owner))
            transform = [world.a, world.b, world.c, world.d, world.tx, world.ty].map(Float.init)
        } else {
            transform = element.transform
        }
        return NativeRenderItem(
            id: element.id,
            zIndex: element.zIndex,
            parentFrame: element.parentFrame,
            localTransform: affineTransform(from: transform)
                .concatenating(safeInverse(parentFrameTransform(element.parentFrame))),
            localProjection: localProjection(transform, parent: element.parentFrame),
            size: CGSize(width: width, height: height),
            opacity: clampOpacity(element.opacity),
            kind: .text(element),
            mask: nativeState.masks[element.id]
        )
    }

    private func parentFrameTransform(_ parentFrame: PaxNodeId?) -> CGAffineTransform {
        guard let parentFrame else {
            return .identity
        }
        if let frame = frameElements.elements[parentFrame] {
            return affineTransform(from: frameWorldCoefficients(frame))
        }
        if let scroller = scrollerElements.elements[parentFrame] {
            return affineTransform(from: scroller.transform)
        }
        return .identity
    }

    private func frameWorldCoefficients(_ frame: FrameElement) -> [Float] {
        guard let owner = frame.transformScroller else { return frame.transform }
        let world = affineTransform(from: frame.transform).concatenating(parentFrameTransform(owner))
        return [world.a, world.b, world.c, world.d, world.tx, world.ty].map(Float.init)
    }

    private func localProjection(_ coefficients: [Float], parent: PaxNodeId?) -> PaxNativeProjection? {
        let parentCoefficients = parent.flatMap { frameElements.elements[$0].map(frameWorldCoefficients)
            ?? scrollerElements.elements[$0]?.transform } ?? [1, 0, 0, 1, 0, 0]
        guard coefficients.count == 16 || parentCoefficients.count == 16 else { return nil }
        guard let world = PaxNativeProjection(coefficients),
              let inverse = PaxNativeProjection(parentCoefficients)?.inverse() else { return .collapsed }
        return inverse * world
    }

    private func safeInverse(_ transform: CGAffineTransform) -> CGAffineTransform {
        let determinant = (transform.a * transform.d) - (transform.b * transform.c)
        guard abs(determinant) > .ulpOfOne else {
            return .identity
        }
        return transform.inverted()
    }

    private func frameTransformInParentFrame(_ frame: FrameElement) -> CGAffineTransform {
        let parentInverse = safeInverse(parentFrameTransform(frame.parentFrame))
        return affineTransform(from: frameWorldCoefficients(frame)).concatenating(parentInverse)
    }

    private func frameSize(_ frame: FrameElement) -> CGSize {
        CGSize(width: max(0, CGFloat(frame.size_x)), height: max(0, CGFloat(frame.size_y)))
    }

    private func scrollerSize(_ scroller: ScrollerElement) -> CGSize {
        CGSize(width: max(0, CGFloat(scroller.size_x)), height: max(0, CGFloat(scroller.size_y)))
    }

    private func scrollerContentSize(_ scroller: ScrollerElement) -> CGSize {
        CGSize(
            width: max(0, CGFloat(scroller.sizeInnerPaneX)),
            height: max(0, CGFloat(scroller.sizeInnerPaneY))
        )
    }

    private func localClipPath(for frame: FrameElement) -> Path? {
        guard frame.clipContent else {
            return nil
        }
        if frame.borderRadius > 0 {
            return nil
        }
        let size = frameSize(frame)
        if let clipPath = frame.clipPath,
           !clipPath.isEmpty,
           let worldPath = parseSVGPath(clipPath) {
            if frame.transform.count == 16 {
                guard let inverse = PaxNativeProjection(frame.transform)?.inverse(),
                      let path = inverse.projectPath(worldPath.cgPath) else { return Path() }
                return Path(path)
            }
            let localPath = worldPath.applying(safeInverse(affineTransform(from: frame.transform)))
            return localPath
        }
        return Path(CGRect(origin: .zero, size: size))
    }

    private func clipSignature(for frame: FrameElement) -> Int {
        guard frame.clipContent else {
            return 0
        }
        var hasher = Hasher()
        hasher.combine(frame.clipContent)
        hasher.combine(frame.borderRadius)
        if frame.borderRadius <= 0 {
            hasher.combine(frame.clipPath)
        }
        combineCGSize(frameSize(frame), into: &hasher)
        return hasher.finalize()
    }

    private func clipSignature(for scroller: ScrollerElement) -> Int {
        guard scroller.clipContent else {
            return 0
        }
        var hasher = Hasher()
        hasher.combine(scroller.clipContent)
        hasher.combine(scroller.borderRadius)
        combineCGSize(scrollerSize(scroller), into: &hasher)
        return hasher.finalize()
    }

    private func sortedNodes(_ nodes: [NativeRenderNode]) -> [NativeRenderNode] {
        nodes.sorted { lhs, rhs in
            if lhs.zIndex == rhs.zIndex {
                return lhs.numericId < rhs.numericId
            }
            return lhs.zIndex < rhs.zIndex
        }
    }

    private func buildRenderTree() -> [NativeRenderNode] {
        let items = sortedRenderItems()
        let itemsByParent = Dictionary(grouping: items, by: { $0.parentFrame })
        let scrollers = sortedElements(scrollerElements.elements)
        let scrollersByParent = Dictionary(grouping: scrollers, by: { $0.parentFrame })
        let framesByParent = Dictionary(
            grouping: Array(frameElements.elements.values),
            by: { $0.parentFrame }
        )

        var activeFrames: [PaxNodeId: Bool] = [:]
        func frameHasNativeDescendants(_ frameId: PaxNodeId) -> Bool {
            if let cached = activeFrames[frameId] {
                return cached
            }
            let hasItems = !(itemsByParent[frameId] ?? []).isEmpty
            let hasScrollers = !(scrollersByParent[frameId] ?? []).isEmpty
            let hasDescendants = (framesByParent[frameId] ?? []).contains { frame in
                frameHasNativeDescendants(frame.id)
            }
            let isActive = hasItems || hasScrollers || hasDescendants || frameElements.elements[frameId]?.inlineSession.isEmpty == false
            activeFrames[frameId] = isActive
            return isActive
        }

        func buildFrameNode(_ frame: FrameElement) -> FrameRenderNode {
            let children = buildChildren(parent: frame.id)
            return FrameRenderNode(
                inlineSession: frame.inlineSession,
                inputPassthrough: frame.inputPassthrough,
                id: frame.id,
                zIndex: frame.zIndex,
                parentFrame: frame.parentFrame,
                localTransform: frameTransformInParentFrame(frame),
                localProjection: localProjection(frameWorldCoefficients(frame), parent: frame.parentFrame),
                size: frameSize(frame),
                opacity: clampOpacity(frame.opacity),
                clipContent: frame.clipContent,
                borderRadius: CGFloat(frame.borderRadius),
                clipPath: localClipPath(for: frame)?.cgPath,
                clipSignature: clipSignature(for: frame),
                children: children
            )
        }

        func buildScrollerNode(_ scroller: ScrollerElement) -> ScrollerRenderNode {
            let children = buildChildren(parent: scroller.id)
            let snapPointsX = scroller.snapPointsX.map { CGFloat($0) }
            let snapPointsY = scroller.snapPointsY.map { CGFloat($0) }
            return ScrollerRenderNode(
                id: scroller.id,
                zIndex: scroller.zIndex,
                parentFrame: scroller.parentFrame,
                localTransform: affineTransform(from: scroller.transform)
                    .concatenating(safeInverse(parentFrameTransform(scroller.parentFrame))),
                localProjection: localProjection(scroller.transform, parent: scroller.parentFrame),
                size: scrollerSize(scroller),
                opacity: clampOpacity(scroller.opacity),
                clipContent: scroller.clipContent,
                borderRadius: CGFloat(scroller.borderRadius),
                clipSignature: clipSignature(for: scroller),
                contentSize: scrollerContentSize(scroller),
                scrollX: scroller.scrollX,
                scrollY: scroller.scrollY,
                presentationScrollX: scroller.presentationScrollX,
                presentationScrollY: scroller.presentationScrollY,
                scrollEnabledX: scroller.scrollEnabledX,
                scrollEnabledY: scroller.scrollEnabledY,
                snapPointsX: snapPointsX,
                snapPointsY: snapPointsY,
                mask: nativeState.masks[scroller.id],
                children: children
            )
        }

        func buildChildren(parent: PaxNodeId?) -> [NativeRenderNode] {
            let frameNodes = (framesByParent[parent] ?? [])
                .filter { frameHasNativeDescendants($0.id) }
                .map { NativeRenderNode.frame(buildFrameNode($0)) }
            let scrollerNodes = (scrollersByParent[parent] ?? [])
                .map { NativeRenderNode.scroller(buildScrollerNode($0)) }
            let itemNodes = (itemsByParent[parent] ?? []).map(NativeRenderNode.item)
            return sortedNodes(frameNodes + scrollerNodes + itemNodes)
        }

        return buildChildren(parent: nil)
    }

    private func item(for id: PaxNodeId) -> NativeRenderItem? {
        if let element = textElements.elements[id] { return textItem(for: element) }
        if let element = glassSurfaceElements.elements[id] { return glassSurfaceItem(for: element) }
        if let element = buttonElements.elements[id] { return buttonItem(for: element) }
        if let element = photoPickerElements.elements[id] { return photoPickerItem(for: element) }
        if let element = checkboxElements.elements[id] { return checkboxItem(for: element) }
        if let element = sliderElements.elements[id] { return sliderItem(for: element) }
        if let element = dropdownElements.elements[id] { return dropdownItem(for: element) }
        if let element = radioListElements.elements[id] { return radioListItem(for: element) }
        if let element = textboxElements.elements[id] { return textboxItem(for: element) }
        if let element = nativeImageElements.elements[id] { return nativeImageItem(for: element) }
        if let element = youtubeVideoElements.elements[id] { return youtubeVideoItem(for: element) }
        if let element = eventBlockerElements.elements[id] { return eventBlockerItem(for: element) }
        return nil
    }

    private func textItem(for element: TextElement) -> NativeRenderItem {
        let measuredWidth = element.size_x >= 0 ? CGFloat(element.size_x) : element.lastMeasuredSize?.width ?? 0
        let measuredHeight = element.size_y >= 0 ? CGFloat(element.size_y) : element.lastMeasuredSize?.height ?? 0

        return renderTextItem(element, width: measuredWidth, height: measuredHeight)
    }

    private func buttonItem(for element: ButtonElement) -> NativeRenderItem {
        renderItem(element: element, kind: .button(element))
    }

    private func photoPickerItem(for element: PhotoPickerElement) -> NativeRenderItem {
        renderItem(element: element, kind: .photoPicker(element))
    }

    private func glassSurfaceItem(for element: GlassSurfaceElement) -> NativeRenderItem {
        renderItem(element: element, kind: .glassSurface(element))
    }

    private func checkboxItem(for element: CheckboxElement) -> NativeRenderItem {
        renderItem(element: element, kind: .checkbox(element))
    }

    private func sliderItem(for element: SliderElement) -> NativeRenderItem {
        renderItem(element: element, kind: .slider(element))
    }

    private func dropdownItem(for element: DropdownElement) -> NativeRenderItem {
        renderItem(element: element, kind: .dropdown(element))
    }

    private func radioListItem(for element: RadioListElement) -> NativeRenderItem {
        renderItem(element: element, kind: .radioList(element))
    }

    private func textboxItem(for element: TextboxElement) -> NativeRenderItem {
        renderItem(element: element, kind: .textbox(element))
    }

    private func nativeImageItem(for element: NativeImageElement) -> NativeRenderItem {
        renderItem(element: element, kind: .nativeImage(element))
    }

    private func youtubeVideoItem(for element: YoutubeVideoElement) -> NativeRenderItem {
        renderItem(element: element, kind: .youtubeVideo(element))
    }

    private func eventBlockerItem(for element: EventBlockerElement) -> NativeRenderItem {
        renderItem(element: element, kind: .eventBlocker(element))
    }

    private func hasInteractiveNativeContent() -> Bool {
        if frameElements.elements.values.contains(where: { !$0.inlineSession.isEmpty }) { return true }
        if textElements.elements.values.contains(where: { $0.editable || ($0.selectable && $0.clip) }) {
            return true
        }
        if !buttonElements.elements.isEmpty
            || !photoPickerElements.elements.isEmpty
            || !checkboxElements.elements.isEmpty
            || !sliderElements.elements.isEmpty
            || !dropdownElements.elements.isEmpty
            || !radioListElements.elements.isEmpty
            || !textboxElements.elements.isEmpty
            || !youtubeVideoElements.elements.isEmpty
            || !eventBlockerElements.elements.isEmpty
        {
            return true
        }
        return scrollerElements.elements.values.contains { scroller in
            scroller.scrollEnabledX || scroller.scrollEnabledY
        }
    }

    public var body: some View {
        Group {
#if os(iOS) || os(tvOS) || os(watchOS)
            PlatformNativeSceneView()
#else
            PlatformNativeSceneView(scene: self, generation: nativeSceneInvalidation.generation)
#endif
        }
            .allowsHitTesting(hasInteractiveNativeContent())
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .transaction { transaction in
            transaction.animation = nil
            transaction.disablesAnimations = true
        }
    }
}

private final class FontRegistrationObserver {
    static let shared = FontRegistrationObserver()
    let scenes = NSHashTable<NativeSceneInvalidation>.weakObjects()
    private var observerInstalled = false
    private var invalidationPending = false
#if os(macOS)
    private(set) var revision: UInt64 = 0
#endif

    private init() {
        installIfNeeded()
    }

    private func installIfNeeded() {
        guard !observerInstalled else {
            return
        }
        observerInstalled = true
        NotificationCenter.default.addObserver(
            forName: .paxFontRegistered,
            object: nil,
            queue: .main
        ) { _ in
            self.scheduleInvalidationIfNeeded()
        }
    }

    private func scheduleInvalidationIfNeeded() {
        guard !invalidationPending else {
            return
        }
        invalidationPending = true
#if os(macOS)
        revision &+= 1
#endif
        DispatchQueue.main.async {
            self.invalidationPending = false
            for scene in self.scenes.allObjects { scene.invalidate() }
        }
    }
}

#if DEBUG
// Counts setter calls, not changed models: an opacity patch must never resize a control.
internal struct NativeGeometryWrites: Equatable {
    var origin = 0
    var size = 0
    var bounds = 0
    var rotation = 0
    var transform = 0
    var opacity = 0
    var stacking = 0
}
#endif

public class NativeSceneInvalidation: ObservableObject {
    public static var singleton: NativeSceneInvalidation { PaxNativeHostState.shared.invalidation }
    @Published public var generation: UInt64 = 0
    static let didInvalidate = Notification.Name("PaxNativeSceneDidInvalidate")
    private var journal = NativeSceneChangeJournal()
    // Work counters keep tests sensitive to accidental whole-tree reconciliation.
    internal var fullReconciliations: UInt64 = 0
    internal var leafUpdates: UInt64 = 0
#if DEBUG
    internal var geometryWrites = NativeGeometryWrites()
#endif

    public func invalidate() {
        invalidate(ids: [], rebuild: true)
    }

    public func invalidate(ids: Set<PaxNodeId>, rebuild: Bool) {
        journal.append(ids: ids, rebuild: rebuild)
        generation = journal.generation
        NotificationCenter.default.post(name: Self.didInvalidate, object: self)
    }

    func changes(since generation: UInt64?) -> NativeSceneChangeJournal.Changes {
        journal.changes(since: generation)
    }
}

private let paxNativeAttributedStringCache = NSCache<NSString, NSAttributedString>()

private func nativeAttributedStringCacheKey(for element: TextElement) -> NSString {
    "\(element.markdown)\u{1F}\(element.content)" as NSString
}

private func cachedNativeAttributedString(for element: TextElement) -> NSAttributedString {
    let key = nativeAttributedStringCacheKey(for: element)
    if let cached = paxNativeAttributedStringCache.object(forKey: key) {
        return cached
    }

    let attributed = NSAttributedString(nativeAttributedString(for: element))
    paxNativeAttributedStringCache.setObject(attributed, forKey: key)
    return attributed
}

private func nativeTextMeasurementSignature(for element: TextElement) -> Int {
    var hasher = Hasher()
    hasher.combine(element.content)
    hasher.combine(element.markdown)
    hasher.combine(element.wrap)
    hasher.combine(element.clip)
    hasher.combine(element.editable)
    hasher.combine(element.selectable)
    combineTextStyle(element.textStyle, into: &hasher)
    if let styleLink = element.style_link {
        combineTextStyle(styleLink, into: &hasher)
    } else {
        hasher.combine(0)
    }
    return hasher.finalize()
}

private func nativeAttributedString(for element: TextElement) -> AttributedString {
    var attributedString: AttributedString
    if element.markdown {
        let htmlAttributedString = nativeHTMLAttributedString(markup: element.content)
        if let htmlAttributedString {
            attributedString = htmlAttributedString
        } else {
            attributedString = (try? AttributedString(
                markdown: element.content,
                options: AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
            )) ?? AttributedString(element.content)
        }
    } else {
        attributedString = AttributedString(element.content)
    }

    for run in attributedString.runs {
        if run.link != nil, let linkStyle = element.style_link {
            attributedString[run.range].font = linkStyle.font.getFont(size: linkStyle.font_size)
            attributedString[run.range].underlineStyle = linkStyle.underline ? .single : .none
            attributedString[run.range].foregroundColor = linkStyle.fill
        }
    }

    return attributedString
}

private func nativeHTMLAttributedString(markup: String) -> AttributedString? {
    let lowered = markup.lowercased()
    guard lowered.contains("<span") || lowered.contains("<pre") else {
        return nil
    }
    if let attributed = nativeHighlightedCodeAttributedString(markup: markup) {
        return attributed
    }
    guard let data = markup.data(using: .utf8) else {
        return nil
    }
    let options: [NSAttributedString.DocumentReadingOptionKey: Any] = [
        .documentType: NSAttributedString.DocumentType.html,
        .characterEncoding: String.Encoding.utf8.rawValue
    ]
    guard let attributed = try? NSAttributedString(
        data: data,
        options: options,
        documentAttributes: nil
    ) else {
        return nil
    }
    return AttributedString(attributed)
}

private func nativeHighlightedCodeAttributedString(markup: String) -> AttributedString? {
    guard markup.lowercased().contains("<pre") else {
        return nil
    }

    let attributed = NSMutableAttributedString(string: "")
    var cursor = markup.startIndex
    var currentColor: Any?

    while cursor < markup.endIndex {
        if markup[cursor] == "<" {
            guard let close = markup[cursor...].firstIndex(of: ">") else {
                return nil
            }
            let tag = String(markup[cursor...close]).lowercased()
            if tag.hasPrefix("<span") {
                currentColor = nativeHexColor(from: tag)
            } else if tag.hasPrefix("</span") {
                currentColor = nil
            }
            cursor = markup.index(after: close)
            continue
        }

        let nextTag = markup[cursor...].firstIndex(of: "<") ?? markup.endIndex
        let text = decodeHTMLEntities(String(markup[cursor..<nextTag]))
        if !text.isEmpty {
            var attributes: [NSAttributedString.Key: Any] = [:]
            if let currentColor {
                attributes[.foregroundColor] = currentColor
            }
            attributed.append(NSAttributedString(string: text, attributes: attributes))
        }
        cursor = nextTag
    }

    return AttributedString(attributed)
}

private func nativeHexColor(from tag: String) -> Any? {
    guard let colorRange = tag.range(of: "color:") else {
        return nil
    }
    var hex = String(tag[colorRange.upperBound...])
    if let end = hex.firstIndex(where: { $0 == ";" || $0 == "\"" || $0 == "'" || $0 == " " }) {
        hex = String(hex[..<end])
    }
    if hex.hasPrefix("#") {
        hex.removeFirst()
    }
    guard hex.count == 6, let value = Int(hex, radix: 16) else {
        return nil
    }

    let red = CGFloat((value >> 16) & 0xff) / 255.0
    let green = CGFloat((value >> 8) & 0xff) / 255.0
    let blue = CGFloat(value & 0xff) / 255.0
    #if os(iOS) || os(tvOS) || os(watchOS)
    return UIColor(red: red, green: green, blue: blue, alpha: 1.0)
    #elseif os(macOS)
    return NSColor(red: red, green: green, blue: blue, alpha: 1.0)
    #else
    return nil
    #endif
}

private func decodeHTMLEntities(_ text: String) -> String {
    text
        .replacingOccurrences(of: "&amp;", with: "&")
        .replacingOccurrences(of: "&lt;", with: "<")
        .replacingOccurrences(of: "&gt;", with: ">")
        .replacingOccurrences(of: "&quot;", with: "\"")
        .replacingOccurrences(of: "&#39;", with: "'")
}

private func textMeasurementConstraint(for element: TextElement, size: CGSize) -> CGSize {
    CGSize(
        width: (element.wrap && element.size_x >= 0) ? size.width : CGFloat.greatestFiniteMagnitude,
        height: (element.size_y >= 0 && element.clip) ? size.height : CGFloat.greatestFiniteMagnitude
    )
}

private func addDefaultForegroundColor(_ color: Color, to mutable: NSMutableAttributedString) {
    let fullRange = NSRange(location: 0, length: mutable.length)
    mutable.enumerateAttribute(.foregroundColor, in: fullRange, options: []) { value, range, _ in
        if value == nil {
            mutable.addAttribute(.foregroundColor, value: platformColor(color), range: range)
        }
    }
}

private func noWrapOverflowFrame(_ frame: CGRect, measured: CGSize, element: TextElement) -> CGRect {
    guard !element.wrap && !element.clip else {
        return frame
    }

    var frame = frame
    let overflow = max(0, ceil(max(0, measured.width)) - frame.width)
    switch element.textStyle.alignment.horizontal {
    case .center:
        frame.origin.x -= overflow * 0.5
    case .trailing:
        frame.origin.x -= overflow
    default:
        break
    }
    frame.size.width += overflow
    return frame
}

private func reportMeasuredTextSizeIfNeeded(_ measuredSize: CGSize, for element: TextElement, dispatcher: NativeInterruptDispatcher = .shared) {
    guard element.size_x < 0 || element.size_y < 0 else {
        return
    }

    let resolvedSize = CGSize(
        width: element.size_x >= 0 ? CGFloat(element.size_x) : ceil(max(0, measuredSize.width)),
        height: element.size_y >= 0 ? CGFloat(element.size_y) : ceil(max(0, measuredSize.height))
    )

    if let previous = element.lastMeasuredSize,
       abs(previous.width - resolvedSize.width) < 0.5,
       abs(previous.height - resolvedSize.height) < 0.5 {
        return
    }

    element.lastMeasuredSize = resolvedSize
    dispatchChassisResizeRequest(
        id: element.id,
        width: Double(resolvedSize.width),
        height: Double(resolvedSize.height),
        dispatcher: dispatcher
    )
}

fileprivate extension NativeRenderingLayer {
    static func fillAutoresizingMask() -> PlatformBaseView.AutoresizingMask {
#if os(iOS) || os(tvOS) || os(watchOS)
        [.flexibleWidth, .flexibleHeight]
#elseif os(macOS)
        [.width, .height]
#endif
    }

    static func makePlatformLeafView(for kind: NativeLeafKind) -> PlatformBaseView {
        let view = makeBasePlatformLeafView(for: kind)
        if kind.wrapsLiquidGlass {
            return PaxNativeLiquidGlassWrappedView(contentView: view)
        }
        return view
    }

    private static func makeBasePlatformLeafView(for kind: NativeLeafKind) -> PlatformBaseView {
        switch kind {
        case .text:
            return PaxNativeTextLeafView()
        case .glassSurface:
            return PaxNativeGlassSurfaceView()
        case .button:
            return PaxNativeButtonView()
        case .photoPicker:
            return PaxNativePhotoPickerView()
        case .checkbox:
            return PaxNativeCheckboxView()
        case .slider:
            return PaxNativeSliderView()
        case .dropdown:
#if os(iOS) || os(tvOS) || os(watchOS)
            return PaxNativeDropdownView()
#elseif os(macOS)
            return PaxNativeDropdownView(frame: .zero, pullsDown: false)
#endif
        case .radioList:
            return PaxNativeRadioListView()
        case .textbox(let element):
            return element.isTextArea ? PaxNativeTextboxAreaView() : PaxNativeTextboxFieldView()
        case .nativeImage:
            return PaxNativeImageView(frame: .zero)
        case .youtubeVideo:
            return PaxNativeYoutubeView()
        case .eventBlocker:
            return PaxNativeEventBlockerView()
        }
    }

    static func updatePlatformLeafView(
        _ view: PlatformBaseView,
        for kind: NativeLeafKind,
        size: CGSize
    ) {
        if let wrapped = view as? PaxNativeLiquidGlassWrappedView {
            wrapped.apply(
                glass: kind.liquidGlass,
                cornerRadius: kind.glassCornerRadius,
                size: size
            )
            updatePlatformLeafView(wrapped.contentView, for: kind, size: size)
            return
        }
        switch kind {
        case .text(let element):
            (view as? PaxNativeTextLeafView)?.apply(element: element, size: size)
        case .glassSurface(let element):
            (view as? PaxNativeGlassSurfaceView)?.apply(
                glass: element.liquidGlass,
                cornerRadius: CGFloat(element.borderRadius),
                size: size
            )
        case .button(let element):
            (view as? PaxNativeButtonView)?.apply(element: element)
        case .photoPicker(let element):
            (view as? PaxNativePhotoPickerView)?.apply(element: element)
        case .checkbox(let element):
            (view as? PaxNativeCheckboxView)?.apply(element: element, size: size)
        case .slider(let element):
            (view as? PaxNativeSliderView)?.apply(element: element)
        case .dropdown(let element):
            (view as? PaxNativeDropdownView)?.apply(element: element)
        case .radioList(let element):
            (view as? PaxNativeRadioListView)?.apply(element: element)
        case .textbox(let element):
            if element.isTextArea {
                (view as? PaxNativeTextboxAreaView)?.apply(element: element, size: size)
            } else {
                (view as? PaxNativeTextboxFieldView)?.apply(element: element)
            }
        case .nativeImage(let element):
            (view as? PaxNativeImageView)?.apply(element: element)
        case .youtubeVideo(let element):
            (view as? PaxNativeYoutubeView)?.apply(element: element)
        case .eventBlocker(let element):
            (view as? PaxNativeEventBlockerView)?.apply(element: element)
        }
    }
}

#if os(iOS) || os(tvOS) || os(watchOS)
private final class PaxNativeEventBlockerView: UIView {
    private let touchSequence = PaxTouchSequence()

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .clear
        isOpaque = false
        isUserInteractionEnabled = true
        isMultipleTouchEnabled = true
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func apply(element: EventBlockerElement) {
        backgroundColor = platformColor(element.background)
    }

    private func forward(_ phase: PaxTouchSequence.Phase, touches: Set<UITouch>) {
        let contacts = touches.map { touch in
            let touchWindow = touch.view?.window ?? window
            let windowPoint = touch.preciseLocation(in: touchWindow)
            let point = NativeInterruptDispatcher.shared.convertWindowPoint(
                windowPoint, in: touchWindow
            ) ?? windowPoint
            return PaxTouchSequence.Contact(
                identifier: Int64(bitPattern: UInt64(UInt(
                    bitPattern: Unmanaged.passUnretained(touch).toOpaque()
                ))),
                x: Double(point.x), y: Double(point.y)
            )
        }
        touchSequence.forward(phase, contacts: contacts)
    }

    // Retain the native hit so the underlying UIScrollView cannot pan. Pax still
    // needs the sequence to hit-test GPU controls above this native underlay.
    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        forward(.began, touches: touches)
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        forward(.moved, touches: touches)
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        forward(.ended, touches: touches)
    }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
        forward(.cancelled, touches: touches)
    }
}

private final class PaxNativeGlassSurfaceView: UIView {
    private let effectView = UIVisualEffectView()
    private var appliedSignature: Int?

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .clear
        isOpaque = false
        isUserInteractionEnabled = false
        clipsToBounds = false
        effectView.frame = bounds
        effectView.autoresizingMask = NativeRenderingLayer.fillAutoresizingMask()
        effectView.isUserInteractionEnabled = false
        addSubview(effectView)
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func apply(glass: AppleLiquidGlassPatchMessage?, cornerRadius: CGFloat, size: CGSize) {
        let signature = liquidGlassViewSignature(glass: glass, cornerRadius: cornerRadius, size: size)
        if appliedSignature == signature {
            return
        }
        clipsToBounds = cornerRadius > 0
        configureLiquidGlassEffectView(effectView, glass: glass, cornerRadius: cornerRadius)
        effectView.frame = CGRect(origin: .zero, size: size)
        effectView.bounds = CGRect(origin: .zero, size: size)
        appliedSignature = signature
    }
}

private final class PaxNativeLiquidGlassWrappedView: UIView {
    let contentView: UIView
    private let glassSurface = PaxNativeGlassSurfaceView()

    init(contentView: UIView) {
        self.contentView = contentView
        super.init(frame: .zero)
        backgroundColor = .clear
        isOpaque = false
        clipsToBounds = false
        glassSurface.isUserInteractionEnabled = false
        addSubview(glassSurface)
        addSubview(contentView)
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func apply(glass: AppleLiquidGlassPatchMessage?, cornerRadius: CGFloat, size: CGSize) {
        let rect = CGRect(origin: .zero, size: size)
        clipsToBounds = cornerRadius > 0
        layer.cornerRadius = cornerRadius
        layer.masksToBounds = cornerRadius > 0
        contentView.clipsToBounds = cornerRadius > 0
        contentView.layer.cornerRadius = cornerRadius
        contentView.layer.masksToBounds = cornerRadius > 0
        glassSurface.frame = rect
        glassSurface.bounds = rect
        contentView.frame = rect
        contentView.bounds = rect
        glassSurface.apply(glass: glass, cornerRadius: cornerRadius, size: size)
    }
}

private func liquidGlassViewSignature(glass: AppleLiquidGlassPatchMessage?, cornerRadius: CGFloat, size: CGSize) -> Int {
    var hasher = Hasher()
    combineLiquidGlass(glass, into: &hasher)
    combineCGFloat(cornerRadius, into: &hasher)
    combineCGSize(size, into: &hasher)
    return hasher.finalize()
}

private func configureLiquidGlassEffectView(
    _ effectView: UIVisualEffectView,
    glass: AppleLiquidGlassPatchMessage?,
    cornerRadius: CGFloat
) {
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    if let glass {
#if os(iOS)
        if #available(iOS 26.0, *) {
            let style: UIGlassEffect.Style = glass.variant.lowercased() == "clear" ? .clear : .regular
            let effect = UIGlassEffect(style: style)
            effect.isInteractive = glass.interactive
            if let tint = glass.tint {
                effect.tintColor = platformColor(tint)
            }
            effectView.effect = effect
        } else {
            effectView.effect = UIBlurEffect(style: .systemUltraThinMaterial)
            effectView.backgroundColor = glass.tint.map { platformColor($0).withAlphaComponent(0.18) } ?? .clear
        }
#else
        effectView.effect = UIBlurEffect(style: .systemUltraThinMaterial)
        effectView.backgroundColor = glass.tint.map { platformColor($0).withAlphaComponent(0.18) } ?? .clear
#endif
    } else {
        effectView.effect = nil
        effectView.backgroundColor = .clear
    }
    effectView.layer.cornerRadius = cornerRadius
    effectView.layer.masksToBounds = cornerRadius > 0
    effectView.clipsToBounds = cornerRadius > 0
    CATransaction.commit()
}

private final class PaxNativeTextLeafView: UIView, UITextViewDelegate {
    private let staticTextLayer = PaxImmediateTextLayer()
    private let selectableView = UITextView()
    private var usingSelectableView = false
    private var suppressChange = false
    private var editableNodeId: PaxNodeId = 0

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .clear
        isOpaque = false
        clipsToBounds = false
        layer.masksToBounds = false
        isUserInteractionEnabled = false

        staticTextLayer.frame = bounds
        staticTextLayer.isWrapped = true
        staticTextLayer.truncationMode = .none
        staticTextLayer.masksToBounds = false
        staticTextLayer.contentsScale = UIScreen.main.scale
        layer.addSublayer(staticTextLayer)

        selectableView.frame = bounds
        selectableView.autoresizingMask = NativeRenderingLayer.fillAutoresizingMask()
        selectableView.backgroundColor = .clear
        selectableView.isScrollEnabled = false
        selectableView.clipsToBounds = false
        selectableView.layer.masksToBounds = false
        selectableView.textContainerInset = .zero
        selectableView.textContainer.lineFragmentPadding = 0
        selectableView.delegate = self

    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func apply(element: TextElement, size: CGSize) {
        clipsToBounds = element.clip
        layer.masksToBounds = element.clip
        selectableView.clipsToBounds = element.clip
        selectableView.layer.masksToBounds = element.clip
        staticTextLayer.masksToBounds = element.clip
        // When clip=false, prefer the static text layer even for selectable text so descenders and
        // other overflow can render outside the frame. Editing still requires the native text view.
        let useSelectableView = element.editable || (element.selectable && element.clip)
        isUserInteractionEnabled = useSelectableView
        selectableView.isUserInteractionEnabled = useSelectableView
        if useSelectableView != usingSelectableView {
            if useSelectableView {
                staticTextLayer.isHidden = true
                addSubview(selectableView)
            } else {
                selectableView.removeFromSuperview()
                staticTextLayer.isHidden = false
            }
            usingSelectableView = useSelectableView
        }

        let rect = CGRect(origin: .zero, size: size)
        staticTextLayer.contentsScale = UIScreen.main.scale
        selectableView.frame = rect
        selectableView.bounds = rect

        let attr = cachedNativeAttributedString(for: element)
        let measurementConstraint = textMeasurementConstraint(for: element, size: size)
        if useSelectableView {
            editableNodeId = element.id
            let mutable = NSMutableAttributedString(attributedString: attr)
            let fullRange = NSRange(location: 0, length: mutable.length)
            let paragraphStyle = NSMutableParagraphStyle()
            paragraphStyle.alignment = platformTextAlignment(element.textStyle.alignmentMultiline)
            paragraphStyle.lineBreakMode = element.wrap ? .byWordWrapping : .byClipping
            let defaultFont = element.textStyle.font.getUIFont(size: element.textStyle.font_size)
            let defaultColor = platformColor(element.textStyle.fill)
            mutable.addAttributes(
                [
                    .font: defaultFont,
                    .paragraphStyle: paragraphStyle
                ],
                range: fullRange
            )
            addDefaultForegroundColor(element.textStyle.fill, to: mutable)
            suppressChange = true
            selectableView.attributedText = mutable
            suppressChange = false
            selectableView.typingAttributes = [
                .font: defaultFont,
                .foregroundColor: defaultColor,
                .paragraphStyle: paragraphStyle
            ]
            selectableView.isEditable = element.editable
            selectableView.isSelectable = element.selectable || element.editable
            selectableView.textContainer.lineBreakMode = element.wrap ? .byWordWrapping : .byClipping
            selectableView.textContainer.widthTracksTextView = element.wrap
            selectableView.textContainer.size = CGSize(
                width: element.wrap ? size.width : CGFloat.greatestFiniteMagnitude,
                height: element.clip ? size.height : CGFloat.greatestFiniteMagnitude
            )
            let measured = selectableView.sizeThatFits(measurementConstraint)
            let alignedFrame = noWrapOverflowFrame(alignedTextLayerFrame(
                containerSize: size,
                measuredTextSize: measured,
                alignment: element.textStyle.alignment,
                clip: element.clip
            ), measured: measured, element: element)
            selectableView.frame = alignedFrame
            selectableView.bounds = CGRect(origin: .zero, size: alignedFrame.size)
            reportMeasuredTextSizeIfNeeded(measured, for: element)
        } else {
            let mutable = NSMutableAttributedString(attributedString: attr)
            let fullRange = NSRange(location: 0, length: mutable.length)
            let paragraphStyle = NSMutableParagraphStyle()
            paragraphStyle.alignment = platformHorizontalTextAlignment(element.textStyle.alignment)
            paragraphStyle.lineBreakMode = element.wrap ? .byWordWrapping : .byClipping
            mutable.addAttributes(
                [
                    .font: element.textStyle.font.getUIFont(size: element.textStyle.font_size),
                    .paragraphStyle: paragraphStyle
                ],
                range: fullRange
            )
            addDefaultForegroundColor(element.textStyle.fill, to: mutable)
            staticTextLayer.alignmentMode = platformLayerTextAlignment(element.textStyle.alignment)
            staticTextLayer.isWrapped = element.wrap
            staticTextLayer.string = mutable
            let measured = mutable.boundingRect(
                with: measurementConstraint,
                options: [.usesLineFragmentOrigin, .usesFontLeading],
                context: nil
            ).integral.size
            staticTextLayer.frame = noWrapOverflowFrame(alignedTextLayerFrame(
                containerSize: size,
                measuredTextSize: measured,
                alignment: element.textStyle.alignment,
                clip: element.clip
            ), measured: measured, element: element)
            reportMeasuredTextSizeIfNeeded(measured, for: element)
        }
    }

    func textViewDidChange(_ textView: UITextView) {
        guard !suppressChange else {
            return
        }
        dispatchTextInput(id: editableNodeId, text: textView.text)
    }
}

private final class PaxNativeButtonView: UIButton {
    private var nodeId: PaxNodeId = 0

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .clear
        layer.masksToBounds = true
        addTarget(self, action: #selector(handleTap), for: .touchUpInside)
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func apply(element: ButtonElement) {
        nodeId = element.id
        setTitle(element.content.isEmpty ? " " : element.content, for: .normal)
        titleLabel?.font = element.style.font.getUIFont(size: element.style.font_size)
        setTitleColor(platformColor(element.style.fill), for: .normal)
        backgroundColor = nativeFillColor(element.color, liquidGlass: element.liquidGlass)
        layer.cornerRadius = CGFloat(element.borderRadius)
        layer.borderWidth = CGFloat(element.outlineStrokeWidth)
        layer.borderColor = platformColor(element.outlineStrokeColor).cgColor
    }

    @objc private func handleTap() {
        dispatchFormButtonClick(id: nodeId)
    }
}

private final class PaxNativePhotoPickerView: UIControl {
    private var element: PhotoPickerElement?
    private var lastTrigger: UInt64?

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .clear
        isOpaque = false
        addTarget(self, action: #selector(handleTap), for: .touchUpInside)
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func apply(element: PhotoPickerElement) {
        self.element = element
        let previousTrigger = lastTrigger
        lastTrigger = element.trigger
        if let previousTrigger, previousTrigger != element.trigger, element.trigger > 0 {
            openPicker()
        }
    }

    @objc private func handleTap() {
        openPicker()
    }

    private func openPicker() {
        guard let element else {
            return
        }
        #if os(iOS)
        NativePhotoPickerCoordinator.shared.open(request: NativePhotoPickerRequest(element: element))
        #else
        dispatchPhotoPicker(
            id: element.id,
            requestId: element.trigger,
            status: "unavailable",
            message: "Photo picking is unavailable on this Apple platform.",
            photos: []
        )
        #endif
    }
}

#if os(iOS)
private final class NativePhotoPickerCoordinator: NSObject, PHPickerViewControllerDelegate, UIImagePickerControllerDelegate, UINavigationControllerDelegate {
    static let shared = NativePhotoPickerCoordinator()

    private var activeRequest: NativePhotoPickerRequest?

    func open(request: NativePhotoPickerRequest) {
        activeRequest = request
        if request.source == "camera" {
            openCamera(request: request)
        } else {
            openLibrary(request: request)
        }
    }

    private func topViewController() -> UIViewController? {
        let scenes = UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .filter { $0.activationState == .foregroundActive }
        let root = scenes
            .flatMap { $0.windows }
            .first { $0.isKeyWindow }?
            .rootViewController
        var current = root
        while let presented = current?.presentedViewController {
            current = presented
        }
        return current
    }

    private func openLibrary(request: NativePhotoPickerRequest) {
        var configuration = PHPickerConfiguration(photoLibrary: .shared())
        configuration.filter = .images
        configuration.selectionLimit = request.allowMultiple ? 0 : 1
        let picker = PHPickerViewController(configuration: configuration)
        picker.delegate = self
        topViewController()?.present(picker, animated: true)
    }

    private func openCamera(request: NativePhotoPickerRequest) {
        guard UIImagePickerController.isSourceTypeAvailable(.camera) else {
            dispatchPhotoPicker(
                id: request.id,
                requestId: request.requestId,
                status: "unavailable",
                message: "Camera is unavailable on this device.",
                photos: []
            )
            return
        }

        switch AVCaptureDevice.authorizationStatus(for: .video) {
        case .authorized:
            presentCamera()
        case .notDetermined:
            AVCaptureDevice.requestAccess(for: .video) { granted in
                DispatchQueue.main.async {
                    granted ? self.presentCameraAfterPermissionGrant() : self.dispatchCameraDenied()
                }
            }
        case .denied, .restricted:
            dispatchCameraDenied()
        @unknown default:
            dispatchCameraDenied()
        }
    }

    private func presentCameraAfterPermissionGrant() {
        // The authorization callback can arrive before the system permission
        // alert has fully dismissed, and UIKit drops an immediate presentation
        // in that transition. Defer only the first-grant path.
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) { [weak self] in
            self?.presentCamera()
        }
    }

    private func presentCamera() {
        let picker = UIImagePickerController()
        picker.sourceType = .camera
        picker.mediaTypes = ["public.image"]
        picker.delegate = self
        picker.modalPresentationStyle = .fullScreen
        topViewController()?.present(picker, animated: true)
    }

    private func dispatchCameraDenied() {
        guard let request = activeRequest else {
            return
        }
        dispatchPhotoPicker(
            id: request.id,
            requestId: request.requestId,
            status: "permission_denied",
            message: "Camera permission is denied or restricted.",
            photos: []
        )
    }

    func picker(_ picker: PHPickerViewController, didFinishPicking results: [PHPickerResult]) {
        picker.dismiss(animated: true)
        guard let request = activeRequest else {
            return
        }
        guard !results.isEmpty else {
            dispatchPhotoPicker(id: request.id, requestId: request.requestId, status: "cancelled", message: nil, photos: [])
            return
        }

        let group = DispatchGroup()
        let lock = NSLock()
        var photos = Array<PhotoPickerSelectedAsset?>(repeating: nil, count: results.count)
        var rejected = 0
        var failures: [String] = []

        for (index, result) in results.enumerated() {
            group.enter()
            let provider = result.itemProvider
            let identifier = provider.registeredTypeIdentifiers.first { identifier in
                UTType(identifier)?.conforms(to: .image) == true
            } ?? UTType.image.identifier

            provider.loadFileRepresentation(forTypeIdentifier: identifier) { url, error in
                defer { group.leave() }
                if let error {
                    lock.lock()
                    failures.append(error.localizedDescription)
                    lock.unlock()
                    return
                }
                guard let url else {
                    lock.lock()
                    failures.append("Photo provider returned no file.")
                    lock.unlock()
                    return
                }
                switch photoPickerAsset(
                    id: request.id,
                    requestId: request.requestId,
                    sourceURL: url,
                    sourceKind: "library",
                    index: index,
                    maxBytes: request.maxBytesPerPhoto
                ) {
                case .success(let asset):
                    lock.lock()
                    photos[index] = asset
                    lock.unlock()
                case .failure(let reason):
                    lock.lock()
                    if reason == .sizeLimitExceeded {
                        rejected += 1
                    } else {
                        failures.append(reason.message)
                    }
                    lock.unlock()
                }
            }
        }

        group.notify(queue: .main) {
            let orderedPhotos = photos.compactMap { $0 }
            let status = rejected > 0 && orderedPhotos.isEmpty ? "size_limit_exceeded" : (orderedPhotos.isEmpty && !failures.isEmpty ? "failed" : "selected")
            let message = rejected > 0
                ? "Skipped \(rejected) photo(s) over the configured byte limit."
                : failures.first
            dispatchPhotoPicker(id: request.id, requestId: request.requestId, status: status, message: message, photos: orderedPhotos)
        }
    }

    func imagePickerControllerDidCancel(_ picker: UIImagePickerController) {
        picker.dismiss(animated: true)
        guard let request = activeRequest else {
            return
        }
        dispatchPhotoPicker(id: request.id, requestId: request.requestId, status: "cancelled", message: nil, photos: [])
    }

    func imagePickerController(_ picker: UIImagePickerController, didFinishPickingMediaWithInfo info: [UIImagePickerController.InfoKey: Any]) {
        picker.dismiss(animated: true)
        guard let request = activeRequest else {
            return
        }
        guard let image = info[.originalImage] as? UIImage,
              let data = image.jpegData(compressionQuality: 0.95)
        else {
            dispatchPhotoPicker(id: request.id, requestId: request.requestId, status: "failed", message: "Camera returned no image.", photos: [])
            return
        }
        if request.maxBytesPerPhoto > 0 && UInt64(data.count) > request.maxBytesPerPhoto {
            dispatchPhotoPicker(
                id: request.id,
                requestId: request.requestId,
                status: "size_limit_exceeded",
                message: "Captured photo exceeds the configured byte limit.",
                photos: []
            )
            return
        }

        photoPickerPrepareTemporaryDirectory()
        let tempURL = photoPickerTemporaryURL(fileName: "camera.jpg", fallbackExtension: "jpg")
        do {
            try data.write(to: tempURL, options: .atomic)
            let (width, height) = photoPickerImageSize(for: tempURL)
            let asset = PhotoPickerSelectedAsset(
                tempId: "\(request.id)-\(request.requestId)-camera-\(UUID().uuidString)",
                fileName: "camera.jpg",
                mimeType: "image/jpeg",
                byteSize: UInt64(data.count),
                width: width,
                height: height,
                sourceKind: "camera",
                handle: tempURL.absoluteString
            )
            dispatchPhotoPicker(id: request.id, requestId: request.requestId, status: "selected", message: nil, photos: [asset])
        } catch {
            dispatchPhotoPicker(id: request.id, requestId: request.requestId, status: "failed", message: error.localizedDescription, photos: [])
        }
    }
}
#endif

private final class PaxNativeCheckboxView: UIButton {
    private var nodeId: PaxNodeId = 0

    override init(frame: CGRect) {
        super.init(frame: frame)
        addTarget(self, action: #selector(handleTap), for: .touchUpInside)
        titleLabel?.textAlignment = .center
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func apply(element: CheckboxElement, size: CGSize) {
        nodeId = element.id
        backgroundColor = nativeFillColor(
            element.checked ? element.backgroundChecked : element.background,
            liquidGlass: element.liquidGlass
        )
        layer.cornerRadius = CGFloat(element.borderRadius)
        layer.borderWidth = CGFloat(element.outlineWidth)
        layer.borderColor = platformColor(element.outlineColor).cgColor
        let checkSize = max(10, min(size.width, size.height) * 0.55)
        titleLabel?.font = UIFont.systemFont(ofSize: checkSize, weight: .bold)
        setTitle(element.checked ? "✓" : "", for: .normal)
        setTitleColor(.white, for: .normal)
    }

    @objc private func handleTap() {
        dispatchFormCheckboxToggle(id: nodeId, state: title(for: .normal)?.isEmpty ?? true)
    }
}

private final class PaxNativeSliderView: UISlider {
    private var nodeId: PaxNodeId = 0
    private var lastDispatchedValue: Float?

    override init(frame: CGRect) {
        super.init(frame: frame)
        isContinuous = true
        addTarget(self, action: #selector(handleChange), for: .valueChanged)
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func apply(element: SliderElement) {
        nodeId = element.id
        minimumValue = Float(element.min)
        maximumValue = Float(element.max > element.min ? element.max : element.min + 1)
        let runtimeValue = Float(element.value)
        if !isTracking {
            if valuesDiffer(value, runtimeValue) {
                setValue(runtimeValue, animated: false)
            }
            lastDispatchedValue = runtimeValue
        }
        minimumTrackTintColor = platformColor(element.accent)
        maximumTrackTintColor = nativeFillColor(element.background, liquidGlass: element.liquidGlass)
    }

    @objc private func handleChange() {
        dispatchCurrentValue()
    }

    private func dispatchCurrentValue() {
        let currentValue = value
        if lastDispatchedValue.map({ valuesDiffer($0, currentValue) }) ?? true {
            lastDispatchedValue = currentValue
            SliderElements.singleton.elements[nodeId]?.value = Double(currentValue)
            dispatchFormSliderChange(id: nodeId, value: Double(currentValue))
        }
    }

    private func valuesDiffer(_ lhs: Float, _ rhs: Float) -> Bool {
        abs(lhs - rhs) > 0.000001
    }
}

private final class PaxNativeDropdownView: UIButton {
    private var nodeId: PaxNodeId = 0

    override init(frame: CGRect) {
        super.init(frame: frame)
        showsMenuAsPrimaryAction = true
        layer.masksToBounds = true
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func apply(element: DropdownElement) {
        nodeId = element.id
        backgroundColor = nativeFillColor(element.background, liquidGlass: element.liquidGlass)
        layer.cornerRadius = CGFloat(element.borderRadius)
        layer.borderWidth = CGFloat(element.strokeWidth)
        layer.borderColor = platformColor(element.strokeColor).cgColor
        titleLabel?.font = element.style.font.getUIFont(size: element.style.font_size)
        setTitleColor(platformColor(element.style.fill), for: .normal)
        let selectedIndex = min(max(Int(element.selectedId), 0), max(element.options.count - 1, 0))
        let title = element.options.indices.contains(selectedIndex) ? element.options[selectedIndex] : ""
        setTitle(title, for: .normal)
        menu = UIMenu(children: element.options.enumerated().map { index, option in
            UIAction(title: option) { _ in
                dispatchFormDropdownChange(id: element.id, selectedId: UInt32(index))
            }
        })
    }
}

private func radioIndicatorImage(
    diameter: CGFloat,
    fill: UIColor,
    outline: UIColor,
    outlineWidth: CGFloat,
    foreground: UIColor,
    selected: Bool
) -> UIImage {
    let markerDiameter = max(diameter, 1)
    let canvasSize = CGSize(width: markerDiameter + 8, height: markerDiameter)
    let renderer = UIGraphicsImageRenderer(size: canvasSize)
    return renderer.image { context in
        let strokeWidth = min(max(outlineWidth, 0), markerDiameter * 0.5)
        let outerRect = CGRect(origin: .zero, size: CGSize(width: markerDiameter, height: markerDiameter))
            .insetBy(dx: strokeWidth * 0.5, dy: strokeWidth * 0.5)

        context.cgContext.setFillColor(fill.cgColor)
        context.cgContext.fillEllipse(in: outerRect)
        if strokeWidth > 0 {
            context.cgContext.setStrokeColor(outline.cgColor)
            context.cgContext.setLineWidth(strokeWidth)
            context.cgContext.strokeEllipse(in: outerRect)
        }
        if selected {
            let dotDiameter = max(4, markerDiameter * 0.36)
            let dotRect = CGRect(
                x: (markerDiameter - dotDiameter) * 0.5,
                y: (markerDiameter - dotDiameter) * 0.5,
                width: dotDiameter,
                height: dotDiameter
            )
            context.cgContext.setFillColor(foreground.cgColor)
            context.cgContext.fillEllipse(in: dotRect)
        }
    }.withRenderingMode(.alwaysOriginal)
}

private final class PaxNativeRadioListView: UIStackView {
    private var nodeId: PaxNodeId = 0

    override init(frame: CGRect) {
        super.init(frame: frame)
        axis = .vertical
        spacing = 6
        alignment = .fill
        distribution = .fillEqually
    }

    required init(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func apply(element: RadioListElement) {
        nodeId = element.id
        if arrangedSubviews.count != element.options.count {
            arrangedSubviews.forEach { view in
                removeArrangedSubview(view)
                view.removeFromSuperview()
            }
            for index in element.options.indices {
                let button = UIButton(type: .system)
                button.tag = index
                button.contentHorizontalAlignment = .left
                button.addTarget(self, action: #selector(selectOption(_:)), for: .touchUpInside)
                addArrangedSubview(button)
            }
        }

        let resolvedFont = element.style.font.getUIFont(size: element.style.font_size)
        let foreground = platformColor(element.style.fill)
        let markerDiameter = max(14, min(resolvedFont.pointSize, 20))
        let unselectedImage = radioIndicatorImage(
            diameter: markerDiameter,
            fill: nativeFillColor(element.background, liquidGlass: element.liquidGlass),
            outline: platformColor(element.outlineColor),
            outlineWidth: CGFloat(element.outlineWidth),
            foreground: foreground,
            selected: false
        )
        let selectedImage = radioIndicatorImage(
            diameter: markerDiameter,
            fill: nativeFillColor(element.backgroundChecked, liquidGlass: element.liquidGlass),
            outline: platformColor(element.outlineColor),
            outlineWidth: CGFloat(element.outlineWidth),
            foreground: foreground,
            selected: true
        )

        for (index, view) in arrangedSubviews.enumerated() {
            guard let button = view as? UIButton else { continue }
            let isSelected = Int(element.selectedId) == index
            button.setTitle(element.options[index], for: .normal)
            button.titleLabel?.font = resolvedFont
            button.setTitleColor(foreground, for: .normal)
            button.setImage(unselectedImage, for: .normal)
            button.setImage(selectedImage, for: .selected)
            button.isSelected = isSelected
            button.accessibilityLabel = element.options[index]
            button.accessibilityTraits = isSelected ? [.button, .selected] : [.button]
        }
    }

    @objc private func selectOption(_ sender: UIButton) {
        dispatchFormRadioListChange(id: nodeId, selectedId: UInt32(sender.tag))
    }
}

// Track a held hardware Return independently of the software keyboard's action.
// UIKit's delegate does not include the key-repeat flag.
private class PaxSubmitTextField: UITextField {
    private var heldReturnCodes = Set<Int>()
    private var submittedHeldReturn = false

    private func returnCodes(_ presses: Set<UIPress>) -> Set<Int> {
        Set(presses.compactMap { press in
            guard let code = press.key?.keyCode.rawValue, code == 40 || code == 88 else { return nil }
            return code // USB HID Return and keypad Enter.
        })
    }

    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        let codes = returnCodes(presses)
        if !codes.isEmpty {
            if heldReturnCodes.isEmpty { submittedHeldReturn = markedTextRange != nil }
            heldReturnCodes.formUnion(codes)
        }
        super.pressesBegan(presses, with: event)
    }

    override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        super.pressesEnded(presses, with: event)
        heldReturnCodes.subtract(returnCodes(presses))
    }

    override func pressesCancelled(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        super.pressesCancelled(presses, with: event)
        heldReturnCodes.subtract(returnCodes(presses))
    }

    override func resignFirstResponder() -> Bool {
        let resigned = super.resignFirstResponder()
        if resigned {
            heldReturnCodes.removeAll()
            submittedHeldReturn = false
        }
        return resigned
    }

    func acceptsReturnSubmission() -> Bool {
        guard markedTextRange == nil else { return false }
        if !heldReturnCodes.isEmpty {
            guard !submittedHeldReturn else { return false }
            submittedHeldReturn = true
        }
        return true
    }
}

private final class PaxNativeTextboxFieldView: PaxSubmitTextField, UITextFieldDelegate {
    private var nodeId: PaxNodeId = 0
    private var isProgrammaticChange = false

    override init(frame: CGRect) {
        super.init(frame: frame)
        borderStyle = .none
        autocorrectionType = .no
        autocapitalizationType = .none
        contentVerticalAlignment = .center
        delegate = self
        addTarget(self, action: #selector(textDidChange), for: .editingChanged)
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func apply(element: TextboxElement) {
        nodeId = element.id
        isProgrammaticChange = true
        if text != element.text {
            text = element.text
        }
        isProgrammaticChange = false
        placeholder = element.placeholder
        font = element.style.font.getUIFont(size: element.style.font_size)
        textColor = platformColor(element.style.fill)
        textAlignment = platformTextAlignment(element.style.alignmentMultiline)
        contentVerticalAlignment = .center
        backgroundColor = nativeFillColor(element.background, liquidGlass: element.liquidGlass)
        layer.cornerRadius = CGFloat(element.borderRadius)
        layer.borderWidth = CGFloat(max(element.outlineWidth, element.strokeWidth))
        layer.borderColor = platformColor(element.outlineWidth > 0 ? element.outlineColor : element.strokeColor).cgColor
        if element.focusOnMount && !isFirstResponder {
            DispatchQueue.main.async { [weak self] in self?.becomeFirstResponder() }
        }
    }

    @objc private func textDidChange() {
        guard !isProgrammaticChange else { return }
        dispatchFormTextboxInput(id: nodeId, text: text ?? "")
    }

    func textFieldDidEndEditing(_ textField: UITextField) {
        dispatchFormTextboxChange(id: nodeId, text: textField.text ?? "")
    }

    func textFieldShouldReturn(_ textField: UITextField) -> Bool {
        guard acceptsReturnSubmission() else { return false }
        dispatchFormTextboxSubmit(id: nodeId, text: textField.text ?? "")
        // Submission does not imply ending editing or dismissing the keyboard.
        return false
    }
}

private final class PaxNativeTextboxAreaView: UITextView, UITextViewDelegate {
    private var nodeId: PaxNodeId = 0
    private var isProgrammaticChange = false

    override init(frame: CGRect, textContainer: NSTextContainer?) {
        super.init(frame: frame, textContainer: textContainer)
        backgroundColor = .clear
        textContainerInset = UIEdgeInsets(top: 6, left: 4, bottom: 6, right: 4)
        delegate = self
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func apply(element: TextboxElement, size _: CGSize) {
        nodeId = element.id
        isProgrammaticChange = true
        if text != element.text {
            text = element.text
        }
        isProgrammaticChange = false
        font = element.style.font.getUIFont(size: element.style.font_size)
        textColor = platformColor(element.style.fill)
        textAlignment = platformTextAlignment(element.style.alignmentMultiline)
        backgroundColor = nativeFillColor(element.background, liquidGlass: element.liquidGlass)
        layer.cornerRadius = CGFloat(element.borderRadius)
        layer.borderWidth = CGFloat(max(element.outlineWidth, element.strokeWidth))
        layer.borderColor = platformColor(element.outlineWidth > 0 ? element.outlineColor : element.strokeColor).cgColor
        if element.focusOnMount && !isFirstResponder {
            DispatchQueue.main.async { [weak self] in self?.becomeFirstResponder() }
        }
    }

    func textViewDidChange(_ textView: UITextView) {
        guard !isProgrammaticChange else { return }
        dispatchFormTextboxInput(id: nodeId, text: textView.text)
    }

    func textViewDidEndEditing(_ textView: UITextView) {
        dispatchFormTextboxChange(id: nodeId, text: textView.text)
    }
}

private final class PaxNativeImageView: UIImageView {
    private var currentURL: String = ""

    override init(frame: CGRect) {
        super.init(frame: frame)
        clipsToBounds = true
        backgroundColor = .clear
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func apply(element: NativeImageElement) {
        if currentURL != element.url {
            currentURL = element.url
            image = loadPlatformImage(path: element.url)
        }
        switch element.fit {
        case "cover":
            contentMode = .scaleAspectFill
        case "fill":
            contentMode = .scaleToFill
        default:
            contentMode = .scaleAspectFit
        }
    }
}

private final class PaxNativeYoutubeView: UIButton {
    private var currentURL: URL?

    override init(frame: CGRect) {
        super.init(frame: frame)
        setTitle("Open Video", for: .normal)
        setTitleColor(.white, for: .normal)
        backgroundColor = UIColor.black.withAlphaComponent(0.85)
        layer.cornerRadius = 12
        addTarget(self, action: #selector(openVideo), for: .touchUpInside)
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func apply(element: YoutubeVideoElement) {
        currentURL = URL(string: element.url)
    }

    @objc private func openVideo() {
        guard let currentURL else { return }
        UIApplication.shared.open(currentURL)
    }
}

private func loadPlatformImage(path: String) -> UIImage? {
    UIImage(contentsOfFile: nativeImageFilePath(from: path))
}
#elseif os(macOS)
private final class PaxNativeEventBlockerView: NSView {
    override var isFlipped: Bool { true }

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
        layer?.backgroundColor = NSColor.clear.cgColor
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func apply(element: EventBlockerElement) {
        layer?.backgroundColor = platformColor(element.background).cgColor
    }
}

private final class PaxNativeGlassSurfaceView: NSView {
    override var isFlipped: Bool { true }
    private var effectView: NSView?
    private var appliedSignature: Int?

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
        layer?.backgroundColor = NSColor.clear.cgColor
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func apply(glass: AppleLiquidGlassPatchMessage?, cornerRadius: CGFloat, size: CGSize) {
        let signature = liquidGlassViewSignature(glass: glass, cornerRadius: cornerRadius, size: size)
        if appliedSignature == signature {
            return
        }
        let rect = CGRect(origin: .zero, size: size)
        let view = configuredLiquidGlassView(glass: glass, cornerRadius: cornerRadius, frame: rect)
        if effectView !== view {
            effectView?.removeFromSuperview()
            addSubview(view, positioned: .below, relativeTo: nil)
            effectView = view
        }
        view.frame = rect
        view.autoresizingMask = NativeRenderingLayer.fillAutoresizingMask()
        appliedSignature = signature
    }
}

private final class PaxNativeLiquidGlassWrappedView: NSView {
    override var isFlipped: Bool { true }
    let contentView: NSView
    private let glassSurface = PaxNativeGlassSurfaceView()

    init(contentView: NSView) {
        self.contentView = contentView
        super.init(frame: .zero)
        wantsLayer = true
        layer?.backgroundColor = NSColor.clear.cgColor
        addSubview(glassSurface)
        addSubview(contentView)
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func apply(glass: AppleLiquidGlassPatchMessage?, cornerRadius: CGFloat, size: CGSize) {
        let rect = CGRect(origin: .zero, size: size)
        layer?.cornerRadius = cornerRadius
        layer?.masksToBounds = cornerRadius > 0
        contentView.layer?.cornerRadius = cornerRadius
        contentView.layer?.masksToBounds = cornerRadius > 0
        glassSurface.frame = rect
        contentView.frame = rect
        glassSurface.apply(glass: glass, cornerRadius: cornerRadius, size: size)
    }
}

private func liquidGlassViewSignature(glass: AppleLiquidGlassPatchMessage?, cornerRadius: CGFloat, size: CGSize) -> Int {
    var hasher = Hasher()
    combineLiquidGlass(glass, into: &hasher)
    combineCGFloat(cornerRadius, into: &hasher)
    combineCGSize(size, into: &hasher)
    return hasher.finalize()
}

private func configuredLiquidGlassView(
    glass: AppleLiquidGlassPatchMessage?,
    cornerRadius: CGFloat,
    frame: CGRect
) -> NSView {
    if let glass {
        if #available(macOS 26.0, *) {
            let view = NSGlassEffectView(frame: frame)
            view.style = glass.variant.lowercased() == "clear" ? .clear : .regular
            view.cornerRadius = cornerRadius
            if let tint = glass.tint {
                view.tintColor = platformColor(tint)
            }
            view.wantsLayer = true
            view.layer?.masksToBounds = cornerRadius > 0
            return view
        }
        let view = NSVisualEffectView(frame: frame)
        view.material = .hudWindow
        view.blendingMode = .withinWindow
        view.state = .active
        view.wantsLayer = true
        view.layer?.cornerRadius = cornerRadius
        view.layer?.masksToBounds = cornerRadius > 0
        if let tint = glass.tint {
            view.layer?.backgroundColor = platformColor(tint).withAlphaComponent(0.18).cgColor
        }
        return view
    }
    let view = NSView(frame: frame)
    view.wantsLayer = true
    view.layer?.backgroundColor = NSColor.clear.cgColor
    return view
}

// AppKit's cell supplies native selection; the surrounding Pax host owns clipping.
private final class PaxNativeLabelCell: NSTextFieldCell {
    private let projectedEditor = PaxProjectedTextView()
    override func fieldEditor(for controlView: NSView) -> NSTextView? {
        projectedEditor.isFieldEditor = true
        projectedEditor.projectionFocusOwner = controlView
        return projectedEditor
    }
    override func drawingRect(forBounds rect: NSRect) -> NSRect { rect }
    override func titleRect(forBounds rect: NSRect) -> NSRect { rect }
}

private final class PaxNativeTextScrollView: NSScrollView {
    var allowsLocalScrolling = false

    override func scrollWheel(with event: NSEvent) {
        if allowsLocalScrolling {
            super.scrollWheel(with: event)
        } else {
            // A read-only Text is part of its containing Scroller, not a nested scroller.
            nextResponder?.scrollWheel(with: event)
        }
    }
}

final class PaxNativeTextLeafView: NSView, NSTextViewDelegate {
    private enum Content {
        case label(NSTextField)
        case document(PaxNativeTextScrollView, NSTextView)
        case staticText(CATextLayer)
    }
    private enum Kind { case label, document, staticText }
    private var content: Content?
    private var kind: Kind?
    private var lastContentSignature: Int?
    private var lastMeasurementConstraint: CGSize?
    private var measuredSize = CGSize.zero
    private var paintFrame = CGRect.zero
    private var attributedText = NSAttributedString(string: "")
    private var editableNodeId: PaxNodeId = 0
    private var suppressChange = false

    override var isFlipped: Bool { true }
    override var isOpaque: Bool { false }
    override var preservesContentDuringLiveResize: Bool { false }

    private var editor: NSTextView? {
        switch content {
        case .label(let field): return field.currentEditor() as? NSTextView
        case .document(_, let text): return text
        default: return nil
        }
    }

    private var ownsFirstResponder: Bool {
        guard let responder = window?.firstResponder as? NSView else { return false }
        return responder.isDescendant(of: self) || (editor.map { responder === $0 } ?? false)
    }

    var hasSelection: Bool {
        // NSTextField's field editor is window-owned, not necessarily our descendant.
        ownsFirstResponder || (editor?.selectedRanges.contains { $0.rangeValue.length > 0 } ?? false)
    }

    func canDetachFromScene(clip: Bool) -> Bool {
        // Use logical paint coverage, excluding the label cell's native alignment insets.
        clip || bounds.contains(paintFrame)
    }

    var paintBounds: CGRect {
        guard layer?.masksToBounds != true else { return bounds }
        switch content {
        case .label(let field): return bounds.union(field.frame)
        case .document(let scroll, _): return bounds.union(scroll.frame)
        case .staticText(let textLayer): return bounds.union(textLayer.frame)
        case nil: return bounds
        }
    }

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
        layerContentsRedrawPolicy = .duringViewResize
        layer?.backgroundColor = NSColor.clear.cgColor
        layer?.isOpaque = false
        layer?.masksToBounds = false
        disableNativeLayerImplicitActions(layer)
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func hitTest(_ point: NSPoint) -> NSView? {
        guard kind != .staticText else { return nil }
        let hit = super.hitTest(point)
        return hit === self ? nil : hit
    }

    private func makeContent(_ next: Kind) {
        switch content {
        case .label(let field): field.removeFromSuperview()
        case .document(let scroll, let text):
            text.delegate = nil
            scroll.documentView = nil
            scroll.removeFromSuperview()
        case .staticText(let textLayer): textLayer.removeFromSuperlayer()
        case nil: break
        }
        content = nil
        switch next {
        case .label:
            let field = PaxProjectedTextField(frame: .zero)
            field.cell = PaxNativeLabelCell(textCell: "")
            field.isBordered = false
            field.isBezeled = false
            field.drawsBackground = false
            field.isEditable = false
            field.isSelectable = true
            field.allowsEditingTextAttributes = true
            field.focusRingType = .none
            field.maximumNumberOfLines = 0
            field.cell?.truncatesLastVisibleLine = false
            field.cell?.isScrollable = false
            field.cell?.usesSingleLineMode = false
            field.wantsLayer = true
            field.layer?.masksToBounds = false
            disableNativeLayerImplicitActions(field.layer)
            addSubview(field)
            content = .label(field)
        case .document:
            let scroll = PaxNativeTextScrollView()
            scroll.contentView = PaxProjectedClipView()
            let text = PaxProjectedTextView()
            scroll.hasVerticalScroller = false
            scroll.hasHorizontalScroller = false
            scroll.drawsBackground = false
            scroll.borderType = .noBorder
            scroll.documentView = text
            scroll.contentView.drawsBackground = false
            scroll.contentView.autoresizesSubviews = false
            text.drawsBackground = false
            text.backgroundColor = .clear
            text.delegate = self
            text.textContainerInset = .zero
            text.textContainer?.lineFragmentPadding = 0
            text.isVerticallyResizable = false
            text.isHorizontallyResizable = false
            text.textContainer?.widthTracksTextView = false
            text.textContainer?.heightTracksTextView = false
            for view in [scroll, scroll.contentView, text] {
                view.wantsLayer = true
                view.layerContentsRedrawPolicy = .duringViewResize
                view.layer?.backgroundColor = NSColor.clear.cgColor
                view.layer?.isOpaque = false
                view.layer?.contentsGravity = .topLeft
                view.layer?.needsDisplayOnBoundsChange = true
                disableNativeLayerImplicitActions(view.layer)
            }
            addSubview(scroll)
            content = .document(scroll, text)
        case .staticText:
            let textLayer = PaxImmediateTextLayer()
            textLayer.truncationMode = .none
            textLayer.backgroundColor = NSColor.clear.cgColor
            textLayer.isOpaque = false
            textLayer.contentsGravity = .topLeft
            textLayer.needsDisplayOnBoundsChange = true
            disableNativeLayerImplicitActions(textLayer)
            layer?.addSublayer(textLayer)
            content = .staticText(textLayer)
        }
        kind = next
        lastContentSignature = nil
        lastMeasurementConstraint = nil
    }

    private func restoreSelection(_ ranges: [NSValue], focused: Bool) {
        if focused {
            switch content {
            case .label(let field): field.selectText(nil)
            case .document(_, let text): window?.makeFirstResponder(text)
            default: break
            }
        }
        guard let editor else { return }
        let length = (editor.string as NSString).length
        let clamped = ranges.map { value -> NSValue in
            let range = value.rangeValue
            let start = min(range.location, length)
            return NSValue(range: NSRange(location: start, length: min(range.length, length - start)))
        }
        if !clamped.isEmpty { editor.selectedRanges = clamped }
    }

    func apply(element: TextElement, size: CGSize) {
        var desired: Kind = element.editable || element.selectable
            ? (element.editable || element.markdown ? .document : .label) : .staticText
        // Downgrading is optional. Keep a live document's selection/composition intact.
        if kind == .document, desired == .label, hasSelection { desired = .document }
        let focused = ownsFirstResponder
        let selection = editor?.selectedRanges ?? []
        let replacing = kind != desired
        if replacing {
            if focused { window?.makeFirstResponder(nil) }
            makeContent(desired)
        }
        layer?.masksToBounds = element.clip
        editableNodeId = element.id
        let font = element.textStyle.font.getNSFont(size: element.textStyle.font_size)
        var hasher = Hasher()
        hasher.combine(nativeTextMeasurementSignature(for: element))
        hasher.combine(platformHorizontalTextAlignment(element.textStyle.alignment).rawValue)
        hasher.combine(element.textStyle.alignment.vertical == .center)
        hasher.combine(element.textStyle.alignment.vertical == .bottom)
        hasher.combine(FontRegistrationObserver.shared.revision)
        hasher.combine(font)
        let signature = hasher.finalize()
        let contentChanged = signature != lastContentSignature
        let paragraph = NSMutableParagraphStyle()
        paragraph.alignment = kind == .staticText
            ? platformHorizontalTextAlignment(element.textStyle.alignment)
            : platformTextAlignment(element.textStyle.alignmentMultiline)
        paragraph.lineBreakMode = element.wrap ? .byWordWrapping : .byClipping
        if contentChanged {
            let mutable = NSMutableAttributedString(attributedString: cachedNativeAttributedString(for: element))
            mutable.addAttributes([.font: font, .paragraphStyle: paragraph],
                range: NSRange(location: 0, length: mutable.length))
            if element.textStyle.underline {
                mutable.addAttribute(.underlineStyle, value: NSUnderlineStyle.single.rawValue,
                    range: NSRange(location: 0, length: mutable.length))
            }
            addDefaultForegroundColor(element.textStyle.fill, to: mutable)
            attributedText = mutable
        }
        let constraint = textMeasurementConstraint(for: element, size: size)
        if contentChanged || lastMeasurementConstraint != constraint {
            // Measure before decorative transforms; newly mounted wrapped NSTextView.fittingSize
            // can return zero. All three representations use the same attributed source/constraint.
            measuredSize = attributedText.boundingRect(with: constraint,
                options: [.usesLineFragmentOrigin, .usesFontLeading], context: nil).integral.size
            if element.editable, attributedText.length == 0,
               let lineHeight = editor?.layoutManager?.defaultLineHeight(for: font) {
                // Empty attributed strings carry no font run; their default metrics
                // are too short for the editor's insertion point and preedit glyphs.
                measuredSize.height = min(constraint.height, ceil(lineHeight))
            }
            lastMeasurementConstraint = constraint
        }
        paintFrame = noWrapOverflowFrame(alignedTextLayerFrame(containerSize: size,
            measuredTextSize: measuredSize, alignment: element.textStyle.alignment, clip: element.clip),
            measured: measuredSize, element: element)
        if element.editable {
            // Uncommitted IME text lives only in AppKit. Reserve the declared editing
            // area even when the committed model is empty or shorter than preedit.
            paintFrame.size.height = max(paintFrame.height, max(1, size.height - paintFrame.minY))
        }
        switch content {
        case .label(let field):
            if contentChanged {
                field.cell?.wraps = element.wrap
                // The shared field editor also consults control defaults on focus.
                field.font = font
                field.textColor = platformColor(element.textStyle.fill)
                field.alignment = paragraph.alignment
                field.attributedStringValue = attributedText
            }
            let frame = field.frame(forAlignmentRect: paintFrame)
            if field.frame != frame { field.frame = frame }
        case .document(let scroll, let text):
            scroll.allowsLocalScrolling = element.editable
            scroll.layer?.masksToBounds = element.clip
            text.layer?.masksToBounds = element.clip
            if contentChanged {
                suppressChange = true
                text.textStorage?.setAttributedString(attributedText)
                suppressChange = false
                text.typingAttributes = [.font: font, .foregroundColor: platformColor(element.textStyle.fill),
                    .paragraphStyle: paragraph]
                text.isEditable = element.editable
                text.isSelectable = element.selectable || element.editable
                text.textContainer?.lineBreakMode = paragraph.lineBreakMode
            }
            // AppKit must not derive wrapping width from a rotated backing-space viewport.
            let container = CGSize(width: element.wrap ? size.width : paintFrame.width,
                height: element.clip ? size.height : CGFloat.greatestFiniteMagnitude)
            if text.textContainer?.containerSize != container { text.textContainer?.containerSize = container }
            let rect = CGRect(origin: .zero, size: paintFrame.size)
            if scroll.frame != paintFrame { scroll.frame = paintFrame }
            if scroll.bounds != rect { scroll.bounds = rect }
            if text.frame != rect { text.frame = rect }
            if text.bounds != rect { text.bounds = rect }
        case .staticText(let textLayer):
            textLayer.masksToBounds = element.clip
            textLayer.contentsScale = window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 1
            if contentChanged {
                textLayer.alignmentMode = platformLayerTextAlignment(element.textStyle.alignment)
                textLayer.isWrapped = element.wrap
                textLayer.string = attributedText
            }
            textLayer.frame = paintFrame
        case nil: break
        }
        if desired != .staticText && (replacing || contentChanged) {
            restoreSelection(selection, focused: focused && replacing)
        }
        setAccessibilityElement(desired == .staticText)
        if desired == .staticText {
            setAccessibilityRole(.staticText)
            setAccessibilityValue(attributedText.string)
        }
        lastContentSignature = signature
        reportMeasuredTextSizeIfNeeded(measuredSize, for: element, dispatcher: paxDispatcher)
    }

    func textDidChange(_ notification: Notification) {
        guard !suppressChange, let text = notification.object as? NSTextView else { return }
        dispatchTextInput(id: editableNodeId, text: text.string, dispatcher: paxDispatcher)
    }
}

private final class PaxNativeButtonView: PaxProjectedButton {
    private var nodeId: PaxNodeId = 0

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        isBordered = false
        bezelStyle = .regularSquare
        wantsLayer = true
        target = self
        action = #selector(handleTap)
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func apply(element: ButtonElement) {
        nodeId = element.id
        title = element.content.isEmpty ? " " : element.content
        font = element.style.font.getNSFont(size: element.style.font_size)
        contentTintColor = platformColor(element.style.fill)
        layer?.backgroundColor = nativeFillColor(element.color, liquidGlass: element.liquidGlass).cgColor
        layer?.cornerRadius = CGFloat(element.borderRadius)
        layer?.borderWidth = CGFloat(element.outlineStrokeWidth)
        layer?.borderColor = platformColor(element.outlineStrokeColor).cgColor
    }

    @objc private func handleTap() {
        dispatchFormButtonClick(id: nodeId, dispatcher: paxDispatcher)
    }
}

private final class PaxNativePhotoPickerView: PaxProjectedButton {
    private var element: PhotoPickerElement?
    private var lastTrigger: UInt64?

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        isBordered = false
        title = ""
        wantsLayer = true
        layer?.backgroundColor = NSColor.clear.cgColor
        target = self
        action = #selector(handleTap)
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func apply(element: PhotoPickerElement) {
        self.element = element
        let previousTrigger = lastTrigger
        lastTrigger = element.trigger
        if let previousTrigger, previousTrigger != element.trigger, element.trigger > 0 {
            openPicker()
        }
    }

    @objc private func handleTap() {
        openPicker()
    }

    private func openPicker() {
        guard let element else {
            return
        }
        NativePhotoPickerCoordinator.shared.open(request: NativePhotoPickerRequest(element: element, dispatcher: paxDispatcher))
    }
}

private final class NativePhotoPickerCoordinator {
    static let shared = NativePhotoPickerCoordinator()

    func open(request: NativePhotoPickerRequest) {
        guard request.source != "camera" else {
            dispatchPhotoPicker(
                id: request.id,
                requestId: request.requestId,
                status: "unavailable",
                message: "Camera capture is not available for macOS PhotoPicker.",
                photos: [],
                dispatcher: request.dispatcher
            )
            return
        }

        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = request.allowMultiple
        panel.allowedContentTypes = [.image]
        panel.begin { response in
            guard response == .OK else {
                dispatchPhotoPicker(id: request.id, requestId: request.requestId, status: "cancelled", message: nil, photos: [], dispatcher: request.dispatcher)
                return
            }

            var photos: [PhotoPickerSelectedAsset] = []
            var rejected = 0
            var failure: String?
            for (index, url) in panel.urls.enumerated() {
                let didStartAccessing = url.startAccessingSecurityScopedResource()
                defer {
                    if didStartAccessing {
                        url.stopAccessingSecurityScopedResource()
                    }
                }
                switch photoPickerAsset(
                    id: request.id,
                    requestId: request.requestId,
                    sourceURL: url,
                    sourceKind: "file",
                    index: index,
                    maxBytes: request.maxBytesPerPhoto
                ) {
                case .success(let asset):
                    photos.append(asset)
                case .failure(let reason):
                    if reason == .sizeLimitExceeded {
                        rejected += 1
                    } else if failure == nil {
                        failure = reason.message
                    }
                }
            }

            let status = rejected > 0 && photos.isEmpty ? "size_limit_exceeded" : (photos.isEmpty && failure != nil ? "failed" : "selected")
            let message = rejected > 0
                ? "Skipped \(rejected) photo(s) over the configured byte limit."
                : failure
            dispatchPhotoPicker(id: request.id, requestId: request.requestId, status: status, message: message, photos: photos, dispatcher: request.dispatcher)
        }
    }
}

private final class PaxNativeCheckboxView: PaxProjectedButton {
    private var nodeId: PaxNodeId = 0

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        isBordered = false
        wantsLayer = true
        target = self
        action = #selector(handleTap)
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func apply(element: CheckboxElement, size: CGSize) {
        nodeId = element.id
        title = element.checked ? "✓" : ""
        font = NSFont.systemFont(ofSize: max(10, min(size.width, size.height) * 0.55), weight: .bold)
        contentTintColor = .white
        layer?.backgroundColor = nativeFillColor(
            element.checked ? element.backgroundChecked : element.background,
            liquidGlass: element.liquidGlass
        ).cgColor
        layer?.cornerRadius = CGFloat(element.borderRadius)
        layer?.borderWidth = CGFloat(element.outlineWidth)
        layer?.borderColor = platformColor(element.outlineColor).cgColor
    }

    @objc private func handleTap() {
        dispatchFormCheckboxToggle(id: nodeId, state: title.isEmpty, dispatcher: paxDispatcher)
    }
}

private final class PaxNativeSliderView: PaxProjectedSlider {
    private var nodeId: PaxNodeId = 0

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
        target = self
        action = #selector(handleChange)
        isContinuous = true
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func apply(element: SliderElement) {
        nodeId = element.id
        minValue = element.min
        maxValue = element.max > element.min ? element.max : element.min + 1
        doubleValue = element.value
    }

    @objc private func handleChange() {
        dispatchFormSliderChange(id: nodeId, value: doubleValue, dispatcher: paxDispatcher)
    }
}

private final class PaxNativeDropdownView: PaxProjectedPopUpButton {
    private var nodeId: PaxNodeId = 0

    override init(frame frameRect: NSRect, pullsDown flag: Bool) {
        super.init(frame: frameRect, pullsDown: flag)
        wantsLayer = true
        target = self
        action = #selector(handleChange)
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func apply(element: DropdownElement) {
        nodeId = element.id
        if itemTitles != element.options {
            removeAllItems()
            addItems(withTitles: element.options)
        }
        let resolvedFont = element.style.font.getNSFont(size: element.style.font_size)
        let resolvedTextColor = platformColor(element.style.fill)
        let titleAttributes: [NSAttributedString.Key: Any] = [
            .font: resolvedFont,
            .foregroundColor: resolvedTextColor,
        ]
        for (index, option) in element.options.enumerated() {
            guard index < itemArray.count else {
                continue
            }
            itemArray[index].attributedTitle = NSAttributedString(
                string: option,
                attributes: titleAttributes
            )
        }
        selectItem(at: min(max(Int(element.selectedId), 0), max(numberOfItems - 1, 0)))
        font = resolvedFont
        attributedTitle = selectedItem?.attributedTitle ?? NSAttributedString(
            string: titleOfSelectedItem ?? "",
            attributes: titleAttributes
        )
        contentTintColor = resolvedTextColor
        appearance = NSAppearance(named: .aqua)
        isBordered = element.liquidGlass == nil
        layer?.backgroundColor = nativeFillColor(element.background, liquidGlass: element.liquidGlass).cgColor
        layer?.cornerRadius = CGFloat(element.borderRadius)
        layer?.borderWidth = CGFloat(element.strokeWidth)
        layer?.borderColor = platformColor(element.strokeColor).cgColor
    }

    @objc private func handleChange() {
        dispatchFormDropdownChange(id: nodeId, selectedId: UInt32(max(indexOfSelectedItem, 0)), dispatcher: paxDispatcher)
    }
}

private func radioIndicatorImage(
    diameter: CGFloat,
    fill: NSColor,
    outline: NSColor,
    outlineWidth: CGFloat,
    foreground: NSColor,
    selected: Bool
) -> NSImage {
    let markerDiameter = max(diameter, 1)
    let canvasSize = NSSize(width: markerDiameter + 8, height: markerDiameter)
    let image = NSImage(size: canvasSize, flipped: false) { _ in
        let strokeWidth = min(max(outlineWidth, 0), markerDiameter * 0.5)
        let outerRect = NSRect(origin: .zero, size: NSSize(width: markerDiameter, height: markerDiameter))
            .insetBy(dx: strokeWidth * 0.5, dy: strokeWidth * 0.5)
        let outerPath = NSBezierPath(ovalIn: outerRect)

        fill.setFill()
        outerPath.fill()
        if strokeWidth > 0 {
            outline.setStroke()
            outerPath.lineWidth = strokeWidth
            outerPath.stroke()
        }
        if selected {
            let dotDiameter = max(4, markerDiameter * 0.36)
            let dotRect = NSRect(
                x: (markerDiameter - dotDiameter) * 0.5,
                y: (markerDiameter - dotDiameter) * 0.5,
                width: dotDiameter,
                height: dotDiameter
            )
            foreground.setFill()
            NSBezierPath(ovalIn: dotRect).fill()
        }
        return true
    }
    image.isTemplate = false
    return image
}

private final class PaxNativeRadioListView: NSStackView {
    private var nodeId: PaxNodeId = 0

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
        orientation = .vertical
        spacing = 6
        alignment = .leading
        distribution = .fillEqually
    }

    required init(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func apply(element: RadioListElement) {
        nodeId = element.id
        if arrangedSubviews.count != element.options.count {
            arrangedSubviews.forEach { view in
                removeArrangedSubview(view)
                view.removeFromSuperview()
            }
            for index in element.options.indices {
                let button = PaxProjectedButton(radioButtonWithTitle: "", target: self, action: #selector(selectOption(_:)))
                button.tag = index
                button.isBordered = false
                button.imagePosition = .imageLeading
                button.imageScaling = .scaleNone
                button.imageHugsTitle = true
                addArrangedSubview(button)
            }
        }

        let resolvedFont = element.style.font.getNSFont(size: element.style.font_size)
        let foreground = platformColor(element.style.fill)
        let markerDiameter = max(14, min(resolvedFont.pointSize, 20))
        let unselectedImage = radioIndicatorImage(
            diameter: markerDiameter,
            fill: nativeFillColor(element.background, liquidGlass: element.liquidGlass),
            outline: platformColor(element.outlineColor),
            outlineWidth: CGFloat(element.outlineWidth),
            foreground: foreground,
            selected: false
        )
        let selectedImage = radioIndicatorImage(
            diameter: markerDiameter,
            fill: nativeFillColor(element.backgroundChecked, liquidGlass: element.liquidGlass),
            outline: platformColor(element.outlineColor),
            outlineWidth: CGFloat(element.outlineWidth),
            foreground: foreground,
            selected: true
        )
        let titleAttributes: [NSAttributedString.Key: Any] = [
            .font: resolvedFont,
            .foregroundColor: foreground,
        ]

        for (index, view) in arrangedSubviews.enumerated() {
            guard let button = view as? NSButton else { continue }
            let isSelected = Int(element.selectedId) == index
            button.attributedTitle = NSAttributedString(
                string: element.options[index],
                attributes: titleAttributes
            )
            button.image = isSelected ? selectedImage : unselectedImage
            button.alternateImage = selectedImage
            button.state = isSelected ? .on : .off
        }
    }

    @objc private func selectOption(_ sender: NSButton) {
        dispatchFormRadioListChange(id: nodeId, selectedId: UInt32(sender.tag), dispatcher: paxDispatcher)
    }
}

private final class VerticallyCenteredTextFieldCell: NSTextFieldCell {
    private let paxFieldEditor = PaxTextboxTextView()

    override func fieldEditor(for controlView: NSView) -> NSTextView? {
        paxFieldEditor.isFieldEditor = true
        paxFieldEditor.activationView = controlView
        return paxFieldEditor
    }

    private func verticallyCenteredRect(for rect: NSRect) -> NSRect {
        var drawingRect = super.drawingRect(forBounds: rect)
        let textHeight = min(drawingRect.height, cellSize(forBounds: rect).height)
        drawingRect.origin.y += max(0, (drawingRect.height - textHeight) * 0.5)
        drawingRect.size.height = textHeight
        return drawingRect
    }

    override func titleRect(forBounds rect: NSRect) -> NSRect {
        verticallyCenteredRect(for: rect)
    }

    override func drawingRect(forBounds rect: NSRect) -> NSRect {
        verticallyCenteredRect(for: rect)
    }

    override func edit(
        withFrame rect: NSRect,
        in controlView: NSView,
        editor textObj: NSText,
        delegate: Any?,
        event: NSEvent?
    ) {
        super.edit(
            withFrame: verticallyCenteredRect(for: rect),
            in: controlView,
            editor: textObj,
            delegate: delegate,
            event: event
        )
    }

    override func select(
        withFrame rect: NSRect,
        in controlView: NSView,
        editor textObj: NSText,
        delegate: Any?,
        start selStart: Int,
        length selLength: Int
    ) {
        super.select(
            withFrame: verticallyCenteredRect(for: rect),
            in: controlView,
            editor: textObj,
            delegate: delegate,
            start: selStart,
            length: selLength
        )
    }
}

private final class PaxNativeTextboxFieldView: PaxProjectedTextField, NSTextFieldDelegate {
    private var nodeId: PaxNodeId = 0
    private var isProgrammaticChange = false

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        cell = VerticallyCenteredTextFieldCell(textCell: "")
        delegate = self
        isBordered = false
        isBezeled = false
        isEditable = true
        isSelectable = true
        isEnabled = true
        drawsBackground = false
        focusRingType = .none
        wantsLayer = true
        layer?.masksToBounds = true
        (cell as? NSTextFieldCell)?.usesSingleLineMode = true
        (cell as? NSTextFieldCell)?.isScrollable = true
        (cell as? NSTextFieldCell)?.wraps = false
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func apply(element: TextboxElement) {
        nodeId = element.id
        isProgrammaticChange = true
        if stringValue != element.text {
            stringValue = element.text
        }
        isProgrammaticChange = false
        placeholderString = element.placeholder
        font = element.style.font.getNSFont(size: element.style.font_size)
        textColor = platformColor(element.style.fill)
        alignment = platformTextAlignment(element.style.alignmentMultiline)
        drawsBackground = false
        layer?.backgroundColor = nativeFillColor(element.background, liquidGlass: element.liquidGlass).cgColor
        layer?.cornerRadius = CGFloat(element.borderRadius)
        layer?.masksToBounds = true
        layer?.borderWidth = CGFloat(max(element.outlineWidth, element.strokeWidth))
        layer?.borderColor = platformColor(element.outlineWidth > 0 ? element.outlineColor : element.strokeColor).cgColor
        if element.focusOnMount, window?.firstResponder !== currentEditor() {
            DispatchQueue.main.async { [weak self] in self?.window?.makeFirstResponder(self) }
        }
    }

    override func textDidChange(_ notification: Notification) {
        guard !isProgrammaticChange else { return }
        dispatchFormTextboxInput(id: nodeId, text: stringValue, dispatcher: paxDispatcher)
    }

    func controlTextDidEndEditing(_ obj: Notification) {
        dispatchFormTextboxChange(id: nodeId, text: stringValue, dispatcher: paxDispatcher)
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
        guard commandSelector == #selector(NSResponder.insertNewline(_:)), !textView.hasMarkedText() else {
            return false
        }
        if NSApp.currentEvent?.isARepeat != true {
            dispatchFormTextboxSubmit(id: nodeId, text: textView.string, dispatcher: paxDispatcher)
        }
        return true
    }
}

private final class PaxNativeTextboxAreaView: NSScrollView, NSTextViewDelegate {
    private let textView = PaxTextboxTextView()
    private var nodeId: PaxNodeId = 0
    private var isProgrammaticChange = false

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        contentView = PaxProjectedClipView()
        borderType = .noBorder
        drawsBackground = false
        hasVerticalScroller = false
        hasHorizontalScroller = false
        textView.drawsBackground = false
        textView.delegate = self
        textView.isEditable = true
        textView.isSelectable = true
        textView.isRichText = false
        textView.importsGraphics = false
        textView.isVerticallyResizable = true
        textView.isHorizontallyResizable = false
        textView.autoresizingMask = [.width]
        textView.minSize = .zero
        textView.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        textView.textContainerInset = NSSize(width: 4, height: 6)
        textView.textContainer?.lineFragmentPadding = 0
        textView.textContainer?.widthTracksTextView = true
        textView.textContainer?.heightTracksTextView = false
        textView.textContainer?.containerSize = NSSize(
            width: frameRect.width,
            height: CGFloat.greatestFiniteMagnitude
        )
        documentView = textView
        wantsLayer = true
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func apply(element: TextboxElement, size: CGSize) {
        nodeId = element.id
        isProgrammaticChange = true
        if textView.string != element.text {
            textView.string = element.text
        }
        isProgrammaticChange = false
        let visibleSize = NSSize(width: max(size.width, 0), height: max(size.height, 0))
        textView.minSize = NSSize(width: 0, height: visibleSize.height)
        textView.textContainer?.containerSize = NSSize(
            width: visibleSize.width,
            height: CGFloat.greatestFiniteMagnitude
        )
        textView.frame = NSRect(origin: .zero, size: visibleSize)
        textView.bounds = NSRect(origin: .zero, size: visibleSize)
        textView.font = element.style.font.getNSFont(size: element.style.font_size)
        textView.textColor = platformColor(element.style.fill)
        textView.alignment = platformTextAlignment(element.style.alignmentMultiline)
        layer?.backgroundColor = nativeFillColor(element.background, liquidGlass: element.liquidGlass).cgColor
        layer?.cornerRadius = CGFloat(element.borderRadius)
        layer?.borderWidth = CGFloat(max(element.outlineWidth, element.strokeWidth))
        layer?.borderColor = platformColor(element.outlineWidth > 0 ? element.outlineColor : element.strokeColor).cgColor
        if element.focusOnMount, window?.firstResponder !== textView {
            DispatchQueue.main.async { [weak self] in self?.window?.makeFirstResponder(self?.textView) }
        }
    }

    func textDidChange(_ notification: Notification) {
        guard !isProgrammaticChange else { return }
        dispatchFormTextboxInput(id: nodeId, text: textView.string, dispatcher: paxDispatcher)
    }

    func textDidEndEditing(_ notification: Notification) {
        dispatchFormTextboxChange(id: nodeId, text: textView.string, dispatcher: paxDispatcher)
    }
}

private final class PaxNativeImageView: PaxProjectedImageView {
    private var currentURL: String = ""

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
        imageScaling = .scaleProportionallyUpOrDown
        imageAlignment = .alignCenter
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func apply(element: NativeImageElement) {
        if currentURL != element.url {
            currentURL = element.url
            image = loadPlatformImage(path: element.url)
        }
        switch element.fit {
        case "cover":
            imageScaling = .scaleAxesIndependently
        case "fill":
            imageScaling = .scaleAxesIndependently
        default:
            imageScaling = .scaleProportionallyUpOrDown
        }
    }
}

private final class PaxNativeYoutubeView: PaxProjectedButton {
    private var currentURL: URL?

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        title = "Open Video"
        isBordered = false
        wantsLayer = true
        layer?.backgroundColor = NSColor.black.withAlphaComponent(0.85).cgColor
        layer?.cornerRadius = 12
        target = self
        action = #selector(openVideo)
        contentTintColor = .white
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func apply(element: YoutubeVideoElement) {
        currentURL = URL(string: element.url)
    }

    @objc private func openVideo() {
        guard let currentURL else { return }
        NSWorkspace.shared.open(currentURL)
    }
}

private func loadPlatformImage(path: String) -> NSImage? {
    NSImage(contentsOfFile: nativeImageFilePath(from: path))
}
#endif

#if os(iOS) || os(tvOS) || os(watchOS)
private struct EventBlockerPlatformView: UIViewRepresentable {
    func makeUIView(context: Context) -> UIView {
        PaxNativeEventBlockerView(frame: .zero)
    }

    func updateUIView(_ uiView: UIView, context: Context) {}
}

private struct PaxTextboxField: UIViewRepresentable {
    let element: TextboxElement

    func makeCoordinator() -> Coordinator {
        Coordinator(id: element.id)
    }

    func makeUIView(context: Context) -> UITextField {
        let field = PaxSubmitTextField()
        field.borderStyle = .none
        field.autocorrectionType = .no
        field.autocapitalizationType = .none
        field.addTarget(context.coordinator, action: #selector(Coordinator.textDidChange(_:)), for: .editingChanged)
        field.delegate = context.coordinator
        return field
    }

    func updateUIView(_ uiView: UITextField, context: Context) {
        context.coordinator.id = element.id
        context.coordinator.isProgrammaticChange = true
        if uiView.text != element.text {
            uiView.text = element.text
        }
        context.coordinator.isProgrammaticChange = false

        uiView.placeholder = element.placeholder
        uiView.font = element.style.font.getUIFont(size: element.style.font_size)
        uiView.textColor = platformColor(element.style.fill)
        uiView.textAlignment = platformTextAlignment(element.style.alignmentMultiline)
        uiView.backgroundColor = nativeFillColor(element.background, liquidGlass: element.liquidGlass)
        uiView.layer.cornerRadius = element.borderRadius
        uiView.layer.borderWidth = CGFloat(max(element.outlineWidth, element.strokeWidth))
        uiView.layer.borderColor = platformColor(element.outlineWidth > 0 ? element.outlineColor : element.strokeColor).cgColor

        if element.focusOnMount && !uiView.isFirstResponder {
            DispatchQueue.main.async {
                uiView.becomeFirstResponder()
            }
        }
    }

    final class Coordinator: NSObject, UITextFieldDelegate {
        var id: PaxNodeId
        var isProgrammaticChange = false

        init(id: PaxNodeId) {
            self.id = id
        }

        @objc func textDidChange(_ sender: UITextField) {
            guard !isProgrammaticChange else {
                return
            }
            dispatchFormTextboxInput(id: id, text: sender.text ?? "")
        }

        func textFieldDidEndEditing(_ textField: UITextField) {
            dispatchFormTextboxChange(id: id, text: textField.text ?? "")
        }

        func textFieldShouldReturn(_ textField: UITextField) -> Bool {
            guard let field = textField as? PaxSubmitTextField, field.acceptsReturnSubmission() else { return false }
            dispatchFormTextboxSubmit(id: id, text: textField.text ?? "")
            return false
        }
    }
}

private struct PaxTextboxArea: UIViewRepresentable {
    let element: TextboxElement

    func makeCoordinator() -> Coordinator {
        Coordinator(id: element.id)
    }

    func makeUIView(context: Context) -> UITextView {
        let view = UITextView()
        view.backgroundColor = .clear
        view.delegate = context.coordinator
        view.textContainerInset = UIEdgeInsets(top: 6, left: 4, bottom: 6, right: 4)
        return view
    }

    func updateUIView(_ uiView: UITextView, context: Context) {
        context.coordinator.id = element.id
        context.coordinator.isProgrammaticChange = true
        if uiView.text != element.text {
            uiView.text = element.text
        }
        context.coordinator.isProgrammaticChange = false

        uiView.font = element.style.font.getUIFont(size: element.style.font_size)
        uiView.textColor = platformColor(element.style.fill)
        uiView.backgroundColor = nativeFillColor(element.background, liquidGlass: element.liquidGlass)
        uiView.layer.cornerRadius = element.borderRadius
        uiView.layer.borderWidth = CGFloat(max(element.outlineWidth, element.strokeWidth))
        uiView.layer.borderColor = platformColor(element.outlineWidth > 0 ? element.outlineColor : element.strokeColor).cgColor
        uiView.textAlignment = platformTextAlignment(element.style.alignmentMultiline)

        if element.focusOnMount && !uiView.isFirstResponder {
            DispatchQueue.main.async {
                uiView.becomeFirstResponder()
            }
        }
    }

    final class Coordinator: NSObject, UITextViewDelegate {
        var id: PaxNodeId
        var isProgrammaticChange = false

        init(id: PaxNodeId) {
            self.id = id
        }

        func textViewDidChange(_ textView: UITextView) {
            guard !isProgrammaticChange else {
                return
            }
            dispatchFormTextboxInput(id: id, text: textView.text)
        }

        func textViewDidEndEditing(_ textView: UITextView) {
            dispatchFormTextboxChange(id: id, text: textView.text)
        }
    }
}

private struct EditableTextView: UIViewRepresentable {
    let element: TextElement

    func makeCoordinator() -> Coordinator {
        Coordinator(id: element.id)
    }

    func makeUIView(context: Context) -> UITextView {
        let view = UITextView()
        view.backgroundColor = .clear
        view.delegate = context.coordinator
        view.isScrollEnabled = false
        view.textContainerInset = .zero
        view.textContainer.lineFragmentPadding = 0
        return view
    }

    func updateUIView(_ uiView: UITextView, context: Context) {
        context.coordinator.id = element.id
        context.coordinator.isProgrammaticChange = true
        if uiView.text != element.content {
            uiView.text = element.content
        }
        context.coordinator.isProgrammaticChange = false

        uiView.font = element.textStyle.font.getUIFont(size: element.textStyle.font_size)
        uiView.textColor = platformColor(element.textStyle.fill)
        uiView.textAlignment = platformTextAlignment(element.textStyle.alignmentMultiline)
        uiView.isEditable = element.editable
        uiView.isSelectable = element.selectable || element.editable
    }

    final class Coordinator: NSObject, UITextViewDelegate {
        var id: PaxNodeId
        var isProgrammaticChange = false

        init(id: PaxNodeId) {
            self.id = id
        }

        func textViewDidChange(_ textView: UITextView) {
            guard !isProgrammaticChange else {
                return
            }
            dispatchTextInput(id: id, text: textView.text)
        }
    }
}
#else
private struct EventBlockerPlatformView: View {
    var body: some View {
        Color.clear
            .contentShape(Rectangle())
    }
}

private struct PaxTextboxField: View {
    let element: TextboxElement

    var body: some View {
        TextField(
            "",
            text: Binding(
                get: { element.text },
                set: {
                    element.text = $0
                    dispatchFormTextboxInput(id: element.id, text: $0)
                    dispatchFormTextboxChange(id: element.id, text: $0)
                }
            ),
            prompt: element.placeholder.isEmpty ? nil : Text(element.placeholder)
        )
        .onSubmit { dispatchFormTextboxSubmit(id: element.id, text: element.text) }
    }
}

private struct PaxTextboxArea: View {
    let element: TextboxElement

    var body: some View {
        TextEditor(
            text: Binding(
                get: { element.text },
                set: {
                    dispatchFormTextboxInput(id: element.id, text: $0)
                    dispatchFormTextboxChange(id: element.id, text: $0)
                }
            )
        )
    }
}

private struct EditableTextView: View {
    let element: TextElement

    var body: some View {
        TextEditor(
            text: Binding(
                get: { element.content },
                set: { dispatchTextInput(id: element.id, text: $0) }
            )
        )
    }
}
#endif

public class TextElements: ObservableObject {
    public static var singleton: TextElements { PaxNativeHostState.shared.textElements }
    @Published public var elements: [PaxNodeId: TextElement] = [:]

    public func add(element: TextElement) {
        elements[element.id] = element
    }

    public func remove(id: PaxNodeId) {
        elements.removeValue(forKey: id)
    }

    public func reset() {
        elements.removeAll()
    }
}

public class FrameElements: ObservableObject {
    public static var singleton: FrameElements { PaxNativeHostState.shared.frameElements }
    @Published public var elements: [PaxNodeId: FrameElement] = [:]

    public func add(element: FrameElement) {
        elements[element.id] = element
    }

    public func remove(id: PaxNodeId) {
        elements.removeValue(forKey: id)
    }

    public func get(id: PaxNodeId) -> FrameElement? {
        elements[id]
    }

    public func reset() {
        elements.removeAll()
    }
}

public class ButtonElements: ObservableObject {
    public static var singleton: ButtonElements { PaxNativeHostState.shared.buttonElements }
    @Published public var elements: [PaxNodeId: ButtonElement] = [:]

    public func add(element: ButtonElement) {
        elements[element.id] = element
    }

    public func remove(id: PaxNodeId) {
        elements.removeValue(forKey: id)
    }

    public func reset() {
        elements.removeAll()
    }
}

public class PhotoPickerElements: ObservableObject {
    public static var singleton: PhotoPickerElements { PaxNativeHostState.shared.photoPickerElements }
    @Published public var elements: [PaxNodeId: PhotoPickerElement] = [:]

    public func add(element: PhotoPickerElement) {
        elements[element.id] = element
    }

    public func remove(id: PaxNodeId) {
        elements.removeValue(forKey: id)
    }

    public func reset() {
        elements.removeAll()
    }
}

public class CheckboxElements: ObservableObject {
    public static var singleton: CheckboxElements { PaxNativeHostState.shared.checkboxElements }
    @Published public var elements: [PaxNodeId: CheckboxElement] = [:]

    public func add(element: CheckboxElement) {
        elements[element.id] = element
    }

    public func remove(id: PaxNodeId) {
        elements.removeValue(forKey: id)
    }

    public func reset() {
        elements.removeAll()
    }
}

public class NativeImageElements: ObservableObject {
    public static var singleton: NativeImageElements { PaxNativeHostState.shared.nativeImageElements }
    @Published public var elements: [PaxNodeId: NativeImageElement] = [:]

    public func add(element: NativeImageElement) {
        elements[element.id] = element
    }

    public func remove(id: PaxNodeId) {
        elements.removeValue(forKey: id)
    }

    public func reset() {
        elements.removeAll()
    }
}

public class YoutubeVideoElements: ObservableObject {
    public static var singleton: YoutubeVideoElements { PaxNativeHostState.shared.youtubeVideoElements }
    @Published public var elements: [PaxNodeId: YoutubeVideoElement] = [:]

    public func add(element: YoutubeVideoElement) {
        elements[element.id] = element
    }

    public func remove(id: PaxNodeId) {
        elements.removeValue(forKey: id)
    }

    public func reset() {
        elements.removeAll()
    }
}

public class DropdownElements: ObservableObject {
    public static var singleton: DropdownElements { PaxNativeHostState.shared.dropdownElements }
    @Published public var elements: [PaxNodeId: DropdownElement] = [:]

    public func add(element: DropdownElement) {
        elements[element.id] = element
    }

    public func remove(id: PaxNodeId) {
        elements.removeValue(forKey: id)
    }

    public func reset() {
        elements.removeAll()
    }
}

public class RadioListElements: ObservableObject {
    public static var singleton: RadioListElements { PaxNativeHostState.shared.radioListElements }
    @Published public var elements: [PaxNodeId: RadioListElement] = [:]

    public func add(element: RadioListElement) {
        elements[element.id] = element
    }

    public func remove(id: PaxNodeId) {
        elements.removeValue(forKey: id)
    }

    public func reset() {
        elements.removeAll()
    }
}

public class SliderElements: ObservableObject {
    public static var singleton: SliderElements { PaxNativeHostState.shared.sliderElements }
    @Published public var elements: [PaxNodeId: SliderElement] = [:]

    public func add(element: SliderElement) {
        elements[element.id] = element
    }

    public func remove(id: PaxNodeId) {
        elements.removeValue(forKey: id)
    }

    public func reset() {
        elements.removeAll()
    }
}

public class TextboxElements: ObservableObject {
    public static var singleton: TextboxElements { PaxNativeHostState.shared.textboxElements }
    @Published public var elements: [PaxNodeId: TextboxElement] = [:]

    public func add(element: TextboxElement) {
        elements[element.id] = element
    }

    public func remove(id: PaxNodeId) {
        elements.removeValue(forKey: id)
    }

    public func reset() {
        elements.removeAll()
    }
}

public class EventBlockerElements: ObservableObject {
    public static var singleton: EventBlockerElements { PaxNativeHostState.shared.eventBlockerElements }
    @Published public var elements: [PaxNodeId: EventBlockerElement] = [:]

    public func add(element: EventBlockerElement) {
        elements[element.id] = element
    }

    public func remove(id: PaxNodeId) {
        elements.removeValue(forKey: id)
    }

    public func reset() {
        elements.removeAll()
    }
}

public class GlassSurfaceElements: ObservableObject {
    public static var singleton: GlassSurfaceElements { PaxNativeHostState.shared.glassSurfaceElements }
    @Published public var elements: [PaxNodeId: GlassSurfaceElement] = [:]

    public func add(element: GlassSurfaceElement) {
        elements[element.id] = element
    }

    public func remove(id: PaxNodeId) {
        elements.removeValue(forKey: id)
    }

    public func reset() {
        elements.removeAll()
    }
}

public class ScrollerElements: ObservableObject {
    public static var singleton: ScrollerElements { PaxNativeHostState.shared.scrollerElements }
    @Published public var elements: [PaxNodeId: ScrollerElement] = [:]

    public func add(element: ScrollerElement) {
        elements[element.id] = element
    }

    public func remove(id: PaxNodeId) {
        elements.removeValue(forKey: id)
    }

    public func get(id: PaxNodeId) -> ScrollerElement? {
        elements[id]
    }

    public func reset() {
        elements.removeAll()
    }
}

#if os(macOS)
extension NativeRenderingLayer.PlatformContainerView: PaxProjectedNativeHost {}
#endif

#if os(macOS)
extension NativeRenderingLayer.PlatformContainerView: PaxNativeInputOwner {}
#endif
