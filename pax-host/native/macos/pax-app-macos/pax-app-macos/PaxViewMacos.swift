//
//  ContentView.swift
//  interface
//
//  Created by Zachary Brown on 4/6/22.
//

import SwiftUI
import Foundation
import Darwin
import QuartzCore
import FlexBuffers
import Messages
import Rendering
import PaxCartridgeAssets
import PaxCartridge

private let disabledPaxLayerActions: [String: CAAction] = [
    "anchorPoint": NSNull(),
    "backgroundColor": NSNull(),
    "bounds": NSNull(),
    "contents": NSNull(),
    "contentsGravity": NSNull(),
    "contentsScale": NSNull(),
    "frame": NSNull(),
    "hidden": NSNull(),
    "opacity": NSNull(),
    "position": NSNull(),
    "sublayers": NSNull(),
    "transform": NSNull(),
]

private func disablePaxLayerImplicitActions(_ layer: CALayer?) {
    layer?.actions = disabledPaxLayerActions
}

fileprivate struct LoadedPaxCartridgeAPI {
    typealias PaxInitEntry = @convention(c) (Float, Float, UnsafePointer<UInt8>?, Int, UnsafePointer<UInt8>?, Int) -> OpaquePointer?
    typealias PaxRequest = @convention(c) (OpaquePointer?, UnsafePointer<UInt8>?, Int, UnsafeMutableRawPointer?, @convention(c) (UnsafeMutableRawPointer?, UInt32, UnsafePointer<UInt8>?, Int) -> Void) -> Void
    typealias PaxInit = @convention(c) (Float, Float) -> OpaquePointer?
    typealias PaxHasPendingProperties = @convention(c) (OpaquePointer?) -> Bool
    typealias PaxSetPropertyWaker = @convention(c) (OpaquePointer?, UInt64, @convention(c) (UInt64) -> Void) -> Void
    typealias PaxSetShutdownWaker = @convention(c) (UInt64, @convention(c) (UInt64) -> Void) -> Void
    typealias PaxPumpShutdowns = @convention(c) () -> UInt64
    typealias PaxDeallocEngine = @convention(c) (OpaquePointer?) -> Void
    typealias PaxInterrupt = @convention(c) (OpaquePointer?, UnsafeRawPointer?) -> Bool
    typealias PaxTick = @convention(c) (
        OpaquePointer?,
        UnsafeMutableRawPointer?,
        Float,
        Float,
        Float
    ) -> UnsafeMutablePointer<NativeMessageQueue>?
    typealias PaxGetLayerCanvasPlan = @convention(c) (
        OpaquePointer?,
        UInt32,
        Float
    ) -> UnsafeMutablePointer<NativeMessageQueue>?
    typealias PaxSurfaceRegistryBeginFrame = @convention(c) (OpaquePointer?, UInt32) -> Void
    typealias PaxSurfaceRegistrySetLayerActive = @convention(c) (OpaquePointer?, UInt32, Bool) -> Void
    typealias PaxSurfaceRegistryRegisterSurface = @convention(c) (
        OpaquePointer?,
        UInt32,
        UnsafePointer<CChar>?,
        UnsafePointer<CChar>?,
        Float,
        Float,
        Int32,
        Float,
        Float,
        UInt32,
        UInt32,
        Float,
        Float,
        UnsafeMutableRawPointer?
    ) -> Void
    typealias PaxRefreshRenderSurfaces = @convention(c) (OpaquePointer?) -> Void
    typealias PaxRender = @convention(c) (OpaquePointer?) -> Void
    typealias PaxDesigntimeInspectTree = @convention(c) (
        OpaquePointer?,
        Int64
    ) -> UnsafeMutablePointer<NativeMessageQueue>?
    typealias PaxDesigntimeInterrupt = @convention(c) (
        OpaquePointer?,
        UnsafePointer<InterruptBuffer>?
    ) -> UnsafeMutablePointer<NativeMessageQueue>?
    typealias PaxDesigntimeActivateAppRevision = @convention(c) (
        OpaquePointer?,
        UnsafePointer<CChar>?
    ) -> Bool
    typealias PaxDesigntimePollAppRevisionActivation = @convention(c) (
        OpaquePointer?,
        UnsafePointer<CChar>?
    ) -> Int32
    typealias PaxDeallocMessageQueue = @convention(c) (UnsafeMutablePointer<NativeMessageQueue>?) -> Void

    let handle: UnsafeMutableRawPointer
    let sourcePath: String
    let paxInitEntry: PaxInitEntry
    let paxRequest: PaxRequest
    let paxInit: PaxInit
    let paxHasPendingProperties: PaxHasPendingProperties
    let paxActivateApplication: PaxDeallocEngine
    let paxSetPropertyWaker: PaxSetPropertyWaker
    let paxSetShutdownWaker: PaxSetShutdownWaker
    let paxPumpShutdowns: PaxPumpShutdowns
    let paxShutdownForReplacement: PaxDeallocEngine
    let paxDeallocEngine: PaxDeallocEngine
    let paxInterrupt: PaxInterrupt
    let paxTick: PaxTick
    let paxGetLayerCanvasPlan: PaxGetLayerCanvasPlan
    let paxSurfaceRegistryBeginFrame: PaxSurfaceRegistryBeginFrame
    let paxSurfaceRegistrySetLayerActive: PaxSurfaceRegistrySetLayerActive
    let paxSurfaceRegistryRegisterSurface: PaxSurfaceRegistryRegisterSurface
    let paxRefreshRenderSurfaces: PaxRefreshRenderSurfaces
    let paxRender: PaxRender
    let paxDesigntimeInspectTree: PaxDesigntimeInspectTree
    let paxDesigntimeRayCast: PaxDesigntimeInterrupt
    let paxDesigntimeScene: PaxDesigntimeInterrupt?
    let paxDesigntimeSelectorQuery: PaxDesigntimeInterrupt
    let paxDesigntimeReplaceNode: PaxDesigntimeInterrupt
    let paxDesigntimePrimeAppRevision: PaxDesigntimeActivateAppRevision?
    let paxDesigntimeRequestAppRevisionActivation: PaxDesigntimeActivateAppRevision?
    let paxDesigntimePollAppRevisionActivation: PaxDesigntimePollAppRevisionActivation?
    let paxDesigntimeCancelAppRevisionActivation: PaxDesigntimeActivateAppRevision?
    let paxDesigntimeActivateAppRevision: PaxDesigntimeActivateAppRevision?
    let paxDeallocMessageQueue: PaxDeallocMessageQueue
}

final class PaxCartridgeRuntime {
    var didPumpShutdowns: ((UInt64) -> Void)?
    private static var reservations: [UnsafeMutableRawPointer: UInt64] = [:]
    // A cartridge may have scheduled Rust destructors beyond its last frame. Pin
    // one loader reference per image, including across close/reopen cycles.
    private static var pinnedHandles = Set<UnsafeMutableRawPointer>()
    private var reservedHandles: [UnsafeMutableRawPointer] = []

    func releaseReservation() {
        for handle in reservedHandles {
            if let token = Self.reservations.removeValue(forKey: handle) { Self.shutdownRoutes.removeValue(forKey: token) }
        }
        reservedHandles.removeAll()
    }

    private var api: LoadedPaxCartridgeAPI?
    private let configuration: PaxHostConfiguration

    init(configuration: PaxHostConfiguration) {
        self.configuration = configuration
    }

    // These routes intentionally outlive views and retain loaded cartridge code.
    private static var shutdownRoutes: [UInt64: () -> Void] = [:]
    private static var nextShutdownToken: UInt64 = 1
    #if DEBUG
    private var retiredAPIs: [LoadedPaxCartridgeAPI] = []
    #endif

    private func defaultCartridgePath() throws -> String {
        if let path = configuration.cartridge { return path }
        if let frameworksURL = Bundle.main.privateFrameworksURL {
            let frameworkURL = frameworksURL
                .appendingPathComponent("PaxCartridge.framework", isDirectory: true)
                .appendingPathComponent("PaxCartridge", isDirectory: false)
            if FileManager.default.fileExists(atPath: frameworkURL.path) {
                return frameworkURL.path
            }
        }

        let fallbackURL = Bundle.main.bundleURL
            .appendingPathComponent("Contents/Frameworks/PaxCartridge.framework/PaxCartridge")
            .standardizedFileURL
        if FileManager.default.fileExists(atPath: fallbackURL.path) {
            return fallbackURL.path
        }

        throw NSError(
            domain: "PaxCartridgeRuntime",
            code: 1,
            userInfo: [NSLocalizedDescriptionKey: "Could not locate the bundled PaxCartridge dylib"]
        )
    }

    private func resolveSymbol<T>(
        handle: UnsafeMutableRawPointer,
        name: String,
        as type: T.Type
    ) throws -> T {
        dlerror()
        guard let symbol = dlsym(handle, name) else {
            let detail = dlerror().map { String(cString: $0) } ?? "missing symbol"
            throw NSError(
                domain: "PaxCartridgeRuntime",
                code: 2,
                userInfo: [NSLocalizedDescriptionKey: "Failed to resolve \(name): \(detail)"]
            )
        }
        return unsafeBitCast(symbol, to: T.self)
    }

    private func resolveOptionalSymbol<T>(
        handle: UnsafeMutableRawPointer,
        name: String,
        as type: T.Type
    ) -> T? {
        dlerror()
        guard let symbol = dlsym(handle, name) else {
            _ = dlerror()
            return nil
        }
        return unsafeBitCast(symbol, to: T.self)
    }

    private func openAPI(at path: String) throws -> LoadedPaxCartridgeAPI {
        // Cargo copies the selected library's names into the launch recipe.
        // Foreign hosts without that recipe use the framework's own metadata.
        let exports: PaxNativeExports
        if let selected = configuration.nativeExports {
            exports = selected
        } else {
            let resource = URL(fileURLWithPath: path).deletingLastPathComponent()
                .appendingPathComponent("Resources/PaxProgramExports.json")
            exports = try JSONDecoder().decode(PaxNativeExports.self, from: Data(contentsOf: resource))
        }
        try exports.validate()
        guard let handle = dlopen(path, RTLD_NOW | RTLD_LOCAL) else {
            let detail = dlerror().map { String(cString: $0) } ?? "dlopen failed"
            throw NSError(
                domain: "PaxCartridgeRuntime",
                code: 3,
                userInfo: [NSLocalizedDescriptionKey: "Failed to open \(path): \(detail)"]
            )
        }

        do {
            let version = try resolveSymbol(handle: handle, name: exports.abiVersion, as: (@convention(c) () -> UInt32).self)
            guard version() == 3 else {
                throw NSError(domain: "PaxCartridgeRuntime", code: 5,
                    userInfo: [NSLocalizedDescriptionKey: "Incompatible Pax cartridge ABI; rebuild the host and cartridge together"])
            }
            if let expected = configuration.programId {
                let identity = try resolveSymbol(handle: handle, name: exports.programId,
                    as: (@convention(c) (UnsafeMutablePointer<UInt8>?, Int) -> Int).self)
                let count = identity(nil, 0)
                guard count == 64 else { throw NSError(domain: "PaxCartridgeRuntime", code: 6,
                    userInfo: [NSLocalizedDescriptionKey: "Invalid cartridge build identity"]) }
                var bytes = [UInt8](repeating: 0, count: count)
                let copied = bytes.withUnsafeMutableBufferPointer { identity($0.baseAddress, $0.count) }
                guard copied == count, String(bytes: bytes, encoding: .utf8) == expected else {
                    throw NSError(domain: "PaxCartridgeRuntime", code: 7,
                        userInfo: [NSLocalizedDescriptionKey: "Launcher and UI library differ; rebuild this Cargo target together"])
                }
            }
            #if DEBUG
            let activateAppRevision = resolveOptionalSymbol(
                handle: handle,
                name: "pax_designtime_activate_app_revision",
                as: LoadedPaxCartridgeAPI.PaxDesigntimeActivateAppRevision.self
            )
            let primeAppRevision = resolveOptionalSymbol(
                handle: handle,
                name: "pax_designtime_prime_app_revision",
                as: LoadedPaxCartridgeAPI.PaxDesigntimeActivateAppRevision.self
            )
            let requestAppRevisionActivation = resolveOptionalSymbol(
                handle: handle,
                name: "pax_designtime_request_app_revision_activation",
                as: LoadedPaxCartridgeAPI.PaxDesigntimeActivateAppRevision.self
            )
            let pollAppRevisionActivation = resolveOptionalSymbol(
                handle: handle,
                name: "pax_designtime_poll_app_revision_activation",
                as: LoadedPaxCartridgeAPI.PaxDesigntimePollAppRevisionActivation.self
            )
            let cancelAppRevisionActivation = resolveOptionalSymbol(
                handle: handle,
                name: "pax_designtime_cancel_app_revision_activation",
                as: LoadedPaxCartridgeAPI.PaxDesigntimeActivateAppRevision.self
            )
            #else
            let activateAppRevision: LoadedPaxCartridgeAPI.PaxDesigntimeActivateAppRevision? = nil
            let primeAppRevision: LoadedPaxCartridgeAPI.PaxDesigntimeActivateAppRevision? = nil
            let requestAppRevisionActivation: LoadedPaxCartridgeAPI.PaxDesigntimeActivateAppRevision? = nil
            let pollAppRevisionActivation: LoadedPaxCartridgeAPI.PaxDesigntimePollAppRevisionActivation? = nil
            let cancelAppRevisionActivation: LoadedPaxCartridgeAPI.PaxDesigntimeActivateAppRevision? = nil
            #endif
            let loaded = LoadedPaxCartridgeAPI(
                handle: handle,
                sourcePath: path,
                paxInitEntry: try resolveSymbol(handle: handle, name: exports.initEntry, as: LoadedPaxCartridgeAPI.PaxInitEntry.self),
                paxRequest: try resolveSymbol(handle: handle, name: "pax_cartridge_request", as: LoadedPaxCartridgeAPI.PaxRequest.self),
                paxInit: try resolveSymbol(handle: handle, name: exports.initializer, as: LoadedPaxCartridgeAPI.PaxInit.self),
                paxHasPendingProperties: try resolveSymbol(handle: handle, name: "pax_has_pending_properties", as: LoadedPaxCartridgeAPI.PaxHasPendingProperties.self),
                paxActivateApplication: try resolveSymbol(handle: handle, name: "pax_activate_application", as: LoadedPaxCartridgeAPI.PaxDeallocEngine.self),
                paxSetPropertyWaker: try resolveSymbol(handle: handle, name: "pax_set_property_waker", as: LoadedPaxCartridgeAPI.PaxSetPropertyWaker.self),
                paxSetShutdownWaker: try resolveSymbol(handle: handle, name: "pax_set_shutdown_waker", as: LoadedPaxCartridgeAPI.PaxSetShutdownWaker.self),
                paxPumpShutdowns: try resolveSymbol(handle: handle, name: "pax_pump_shutdowns", as: LoadedPaxCartridgeAPI.PaxPumpShutdowns.self),
                paxShutdownForReplacement: try resolveSymbol(handle: handle, name: "pax_shutdown_for_replacement", as: LoadedPaxCartridgeAPI.PaxDeallocEngine.self),
                paxDeallocEngine: try resolveSymbol(handle: handle, name: "pax_dealloc_engine", as: LoadedPaxCartridgeAPI.PaxDeallocEngine.self),
                paxInterrupt: try resolveSymbol(handle: handle, name: "pax_interrupt", as: LoadedPaxCartridgeAPI.PaxInterrupt.self),
                paxTick: try resolveSymbol(handle: handle, name: "pax_tick", as: LoadedPaxCartridgeAPI.PaxTick.self),
                paxGetLayerCanvasPlan: try resolveSymbol(handle: handle, name: "pax_get_layer_canvas_plan", as: LoadedPaxCartridgeAPI.PaxGetLayerCanvasPlan.self),
                paxSurfaceRegistryBeginFrame: try resolveSymbol(handle: handle, name: "pax_surface_registry_begin_frame", as: LoadedPaxCartridgeAPI.PaxSurfaceRegistryBeginFrame.self),
                paxSurfaceRegistrySetLayerActive: try resolveSymbol(handle: handle, name: "pax_surface_registry_set_layer_active", as: LoadedPaxCartridgeAPI.PaxSurfaceRegistrySetLayerActive.self),
                paxSurfaceRegistryRegisterSurface: try resolveSymbol(handle: handle, name: "pax_surface_registry_register_surface", as: LoadedPaxCartridgeAPI.PaxSurfaceRegistryRegisterSurface.self),
                paxRefreshRenderSurfaces: try resolveSymbol(handle: handle, name: "pax_refresh_render_surfaces", as: LoadedPaxCartridgeAPI.PaxRefreshRenderSurfaces.self),
                paxRender: try resolveSymbol(handle: handle, name: "pax_render", as: LoadedPaxCartridgeAPI.PaxRender.self),
                paxDesigntimeInspectTree: try resolveSymbol(handle: handle, name: "pax_designtime_inspect_tree", as: LoadedPaxCartridgeAPI.PaxDesigntimeInspectTree.self),
                paxDesigntimeRayCast: try resolveSymbol(handle: handle, name: "pax_designtime_ray_cast", as: LoadedPaxCartridgeAPI.PaxDesigntimeInterrupt.self),
                paxDesigntimeScene: resolveOptionalSymbol(handle: handle, name: "pax_designtime_scene", as: LoadedPaxCartridgeAPI.PaxDesigntimeInterrupt.self),
                paxDesigntimeSelectorQuery: try resolveSymbol(handle: handle, name: "pax_designtime_selector_query", as: LoadedPaxCartridgeAPI.PaxDesigntimeInterrupt.self),
                paxDesigntimeReplaceNode: try resolveSymbol(handle: handle, name: "pax_designtime_replace_node", as: LoadedPaxCartridgeAPI.PaxDesigntimeInterrupt.self),
                paxDesigntimePrimeAppRevision: primeAppRevision,
                paxDesigntimeRequestAppRevisionActivation: requestAppRevisionActivation,
                paxDesigntimePollAppRevisionActivation: pollAppRevisionActivation,
                paxDesigntimeCancelAppRevisionActivation: cancelAppRevisionActivation,
                paxDesigntimeActivateAppRevision: activateAppRevision,
                paxDeallocMessageQueue: try resolveSymbol(handle: handle, name: "pax_dealloc_message_queue", as: LoadedPaxCartridgeAPI.PaxDeallocMessageQueue.self)
            )
            guard Self.reservations[handle] == nil else {
                throw NSError(domain: "PaxCartridgeRuntime", code: 9,
                    userInfo: [NSLocalizedDescriptionKey: "This cartridge already owns a live mount"])
            }
            let token = Self.nextShutdownToken
            Self.nextShutdownToken += 1
            Self.reservations[handle] = token
            reservedHandles.append(handle)
            Self.shutdownRoutes[token] = { [weak self] in self?.didPumpShutdowns?(loaded.paxPumpShutdowns()) }
            loaded.paxSetShutdownWaker(token) { token in
                DispatchQueue.main.async { PaxCartridgeRuntime.shutdownRoutes[token]?() }
            }
            if !Self.pinnedHandles.insert(handle).inserted { dlclose(handle) }
            return loaded
        } catch {
            dlclose(handle)
            throw error
        }
    }

    private func currentAPI() throws -> LoadedPaxCartridgeAPI {
        if let api {
            return api
        }
        let loaded = try openAPI(at: try defaultCartridgePath())
        api = loaded
        return loaded
    }

    #if DEBUG
    fileprivate func prepareReload(from path: String) throws -> LoadedPaxCartridgeAPI {
        let prepared = try openAPI(at: path)
        var missingHooks: [String] = []
        if prepared.paxDesigntimePrimeAppRevision == nil {
            missingHooks.append("pax_designtime_prime_app_revision")
        }
        if prepared.paxDesigntimeRequestAppRevisionActivation == nil {
            missingHooks.append("pax_designtime_request_app_revision_activation")
        }
        if prepared.paxDesigntimePollAppRevisionActivation == nil {
            missingHooks.append("pax_designtime_poll_app_revision_activation")
        }
        if prepared.paxDesigntimeCancelAppRevisionActivation == nil {
            missingHooks.append("pax_designtime_cancel_app_revision_activation")
        }
        if prepared.paxDesigntimeActivateAppRevision == nil {
            missingHooks.append("pax_designtime_activate_app_revision")
        }
        guard missingHooks.isEmpty else {
            throw NSError(
                domain: "PaxCartridgeRuntime",
                code: 4,
                userInfo: [
                    NSLocalizedDescriptionKey:
                        "Reload candidate is not designtime-enabled; missing required revision hook(s): \(missingHooks.joined(separator: ", "))"
                ]
            )
        }
        return prepared
    }

    fileprivate func abandonPreparedAPI(_ prepared: LoadedPaxCartridgeAPI) {
        // Configuration may have exported shared values or started external
        // work. Discarding a candidate is not proof its Rust drop code is idle.
        retiredAPIs.append(prepared)
    }

    fileprivate func activatePreparedAPI(_ prepared: LoadedPaxCartridgeAPI) {
        if let current = api {
            retiredAPIs.append(current)
        }
        api = prepared
    }

    fileprivate func requestAppRevisionActivation(
        _ prepared: LoadedPaxCartridgeAPI,
        engineContainer: OpaquePointer?,
        logicRevisionId: String
    ) -> Bool {
        guard let request = prepared.paxDesigntimeRequestAppRevisionActivation else {
            return false
        }
        return logicRevisionId.withCString { revisionId in
            request(engineContainer, revisionId)
        }
    }

    fileprivate func pollAppRevisionActivation(
        _ prepared: LoadedPaxCartridgeAPI,
        engineContainer: OpaquePointer?,
        logicRevisionId: String
    ) -> Int32 {
        guard let poll = prepared.paxDesigntimePollAppRevisionActivation else {
            return 0
        }
        return logicRevisionId.withCString { revisionId in
            poll(engineContainer, revisionId)
        }
    }

    fileprivate func cancelAppRevisionActivation(
        _ prepared: LoadedPaxCartridgeAPI,
        engineContainer: OpaquePointer?,
        logicRevisionId: String
    ) -> Bool {
        guard let cancel = prepared.paxDesigntimeCancelAppRevisionActivation else {
            return false
        }
        return logicRevisionId.withCString { revisionId in
            cancel(engineContainer, revisionId)
        }
    }

    fileprivate func activateAppRevision(
        _ prepared: LoadedPaxCartridgeAPI,
        engineContainer: OpaquePointer?,
        logicRevisionId: String
    ) -> Bool {
        guard let activate = prepared.paxDesigntimeActivateAppRevision else {
            return false
        }
        return logicRevisionId.withCString { revisionId in
            activate(engineContainer, revisionId)
        }
    }

    fileprivate func primeAppRevision(
        _ prepared: LoadedPaxCartridgeAPI,
        engineContainer: OpaquePointer?,
        logicRevisionId: String
    ) -> Bool {
        guard let primeAppRevision = prepared.paxDesigntimePrimeAppRevision else {
            return false
        }
        return logicRevisionId.withCString { revisionId in
            primeAppRevision(engineContainer, revisionId)
        }
    }
    #endif

    func prepareEngine(data: [UInt8]) throws -> OpaquePointer {
        let api = try currentAPI()
        let entry = Array((configuration.entry ?? "").utf8)
        let engine = entry.withUnsafeBufferPointer { entry in
            data.withUnsafeBufferPointer { data in
                api.paxInitEntry(0, 0, entry.baseAddress, entry.count, data.baseAddress, data.count)
            }
        }
        guard let engine else {
            throw NSError(domain: "PaxCartridgeRuntime", code: 10,
                userInfo: [NSLocalizedDescriptionKey: "Cartridge initializer failed"])
        }
        if let address = configuration.designServerAddress {
            do {
                typealias Connect = @convention(c) (OpaquePointer, UnsafePointer<UInt8>?, Int) -> Bool
                let connect = try resolveSymbol(handle: api.handle, name: "pax_designtime_connect_local_server", as: Connect.self)
                guard Array(address.utf8).withUnsafeBufferPointer({ connect(engine, $0.baseAddress, $0.count) }) else {
                    throw NSError(domain: "PaxCartridgeRuntime", code: 11,
                        userInfo: [NSLocalizedDescriptionKey: "Guest could not open its development session"])
                }
            } catch {
                api.paxDeallocEngine(engine)
                throw error
            }
        }
        return engine
    }

    func request(_ engine: OpaquePointer, data: [UInt8], context: UnsafeMutableRawPointer?, reply: @escaping @convention(c) (UnsafeMutableRawPointer?, UInt32, UnsafePointer<UInt8>?, Int) -> Void) {
        do {
            let api = try currentAPI()
            data.withUnsafeBufferPointer { api.paxRequest(engine, $0.baseAddress, Int($0.count), context, reply) }
        } catch {
            let bytes = Array(String(describing: error).utf8)
            bytes.withUnsafeBufferPointer { reply(context, 1, $0.baseAddress, Int($0.count)) }
        }
    }

    func activateApplication(_ engine: OpaquePointer?) {
        do { try currentAPI().paxActivateApplication(engine) }
        catch { print("Failed to activate Pax application: \(error)") }
    }

    func hasPendingProperties(_ engine: OpaquePointer?) -> Bool {
        (try? currentAPI().paxHasPendingProperties(engine)) ?? false
    }

    func setPropertyWaker(_ engineContainer: OpaquePointer?, token: UInt64, wake: @convention(c) (UInt64) -> Void) {
        do { try currentAPI().paxSetPropertyWaker(engineContainer, token, wake) }
        catch { print("Failed to install Pax property waker: \(error)") }
    }

    func shutdownForReplacement(_ engine: OpaquePointer?) {
        api?.paxShutdownForReplacement(engine)
    }

    func pumpShutdowns() -> UInt64 { api?.paxPumpShutdowns() ?? 0 }

    func deallocEngine(_ engineContainer: OpaquePointer?) {
        guard let api else {
            return
        }
        api.paxDeallocEngine(engineContainer)
    }

    @discardableResult
    func interrupt(_ engineContainer: OpaquePointer?, _ interrupt: UnsafeRawPointer?) -> Bool {
        do {
            return try currentAPI().paxInterrupt(engineContainer, interrupt)
        } catch {
            print("Failed to send Pax interrupt: \(error)")
            return false
        }
    }

    func tick(
        _ engineContainer: OpaquePointer?,
        cgContext: UnsafeMutableRawPointer?,
        width: Float,
        height: Float,
        scale: Float
    ) -> UnsafeMutablePointer<NativeMessageQueue>? {
        do {
            return try currentAPI().paxTick(engineContainer, cgContext, width, height, scale)
        } catch {
            print("Failed to tick Pax cartridge: \(error)")
            return nil
        }
    }

    func getLayerCanvasPlan(
        _ engineContainer: OpaquePointer?,
        layerId: UInt32,
        scale: Float
    ) -> UnsafeMutablePointer<NativeMessageQueue>? {
        do {
            return try currentAPI().paxGetLayerCanvasPlan(engineContainer, layerId, scale)
        } catch {
            print("Failed to fetch layer canvas plan: \(error)")
            return nil
        }
    }

    func surfaceRegistryBeginFrame(_ engineContainer: OpaquePointer?, layerCount: UInt32) {
        guard let api = try? currentAPI() else {
            return
        }
        api.paxSurfaceRegistryBeginFrame(engineContainer, layerCount)
    }

    func surfaceRegistrySetLayerActive(
        _ engineContainer: OpaquePointer?,
        layerId: UInt32,
        active: Bool
    ) {
        guard let api = try? currentAPI() else {
            return
        }
        api.paxSurfaceRegistrySetLayerActive(engineContainer, layerId, active)
    }

    func surfaceRegistryRegisterSurface(
        _ engineContainer: OpaquePointer?,
        layerId: UInt32,
        key: UnsafePointer<CChar>?,
        hostSignature: UnsafePointer<CChar>?,
        originX: Float,
        originY: Float,
        replayPriority: Int32,
        logicalWidth: Float,
        logicalHeight: Float,
        surfaceWidth: UInt32,
        surfaceHeight: UInt32,
        dprX: Float,
        dprY: Float,
        layerPointer: UnsafeMutableRawPointer?
    ) {
        guard let api = try? currentAPI() else {
            return
        }
        api.paxSurfaceRegistryRegisterSurface(
            engineContainer,
            layerId,
            key,
            hostSignature,
            originX,
            originY,
            replayPriority,
            logicalWidth,
            logicalHeight,
            surfaceWidth,
            surfaceHeight,
            dprX,
            dprY,
            layerPointer
        )
    }

    func refreshRenderSurfaces(_ engineContainer: OpaquePointer?) {
        guard let api = try? currentAPI() else {
            return
        }
        api.paxRefreshRenderSurfaces(engineContainer)
    }

    func render(_ engineContainer: OpaquePointer?) {
        guard let api = try? currentAPI() else {
            return
        }
        api.paxRender(engineContainer)
    }

    func inspectScene(_ engine: OpaquePointer, _ request: inout InterruptBuffer) -> UnsafeMutablePointer<NativeMessageQueue>? {
        guard let inspect = try? currentAPI().paxDesigntimeScene else { return nil }
        return inspect(engine, &request)
    }

    func designtimeInspectTree(
        _ engineContainer: OpaquePointer?,
        maxDepth: Int64
    ) -> UnsafeMutablePointer<NativeMessageQueue>? {
        do {
            return try currentAPI().paxDesigntimeInspectTree(engineContainer, maxDepth)
        } catch {
            print("Failed to inspect Pax tree: \(error)")
            return nil
        }
    }

    func designtimeRayCast(
        _ engineContainer: OpaquePointer?,
        request: UnsafePointer<InterruptBuffer>?
    ) -> UnsafeMutablePointer<NativeMessageQueue>? {
        do {
            return try currentAPI().paxDesigntimeRayCast(engineContainer, request)
        } catch {
            print("Failed to perform Pax ray-cast: \(error)")
            return nil
        }
    }

    func designtimeSelectorQuery(
        _ engineContainer: OpaquePointer?,
        request: UnsafePointer<InterruptBuffer>?
    ) -> UnsafeMutablePointer<NativeMessageQueue>? {
        do {
            return try currentAPI().paxDesigntimeSelectorQuery(engineContainer, request)
        } catch {
            print("Failed to perform Pax selector query: \(error)")
            return nil
        }
    }

    func designtimeReplaceNode(
        _ engineContainer: OpaquePointer?,
        request: UnsafePointer<InterruptBuffer>?
    ) -> UnsafeMutablePointer<NativeMessageQueue>? {
        do {
            return try currentAPI().paxDesigntimeReplaceNode(engineContainer, request)
        } catch {
            print("Failed to replace Pax node: \(error)")
            return nil
        }
    }

    func deallocMessageQueue(_ queue: UnsafeMutablePointer<NativeMessageQueue>?) {
        guard let api = try? currentAPI() else {
            return
        }
        api.paxDeallocMessageQueue(queue)
    }
}

private struct PaxDevLookRequest: Codable {
    let request_id: String
    let kind: String
    let output_dir: String
    let scale: Double
    let period_ms: UInt64
    let duration_ms: UInt64
    let format: String
    let quality: Double?
    let thumbnail_expires_at_ms: UInt64?
}

private struct PaxDevRequestEnvelope: Codable {
    let request_id: String
    let kind: String
}

private struct PaxDevCapture: Codable {
    let path: String
    let width: Int
    let height: Int
    let captured_at_ms: UInt64
}

private struct PaxDevLookResponse: Codable {
    let request_id: String
    let status: String
    let captures: [PaxDevCapture]
    let error: String?
}

private struct PaxDevInspectTreeRequest: Codable {
    let request_id: String
    let kind: String
    let max_depth: Int?
}

private struct PaxDevInspectTreePayload: Codable {
    let status: String
    let node_count: Int?
    let tree_json: String?
    let error: String?
}

private struct PaxDevInspectTreeResponse: Codable {
    let request_id: String
    let status: String
    let node_count: Int?
    let tree_json: String?
    let error: String?
}

private struct PaxDevRayCastRequest: Codable {
    let request_id: String
    let kind: String
    let x: Double
    let y: Double
    let hit_invisible: Bool
}

private struct PaxDevRayCastBridgeRequest: Codable {
    let x: Double
    let y: Double
    let hit_invisible: Bool
}

private struct PaxDevNodeListPayload: Codable {
    let status: String
    let node_count: Int?
    let nodes_json: String?
    let error: String?
}

private struct PaxDevRayCastResponse: Codable {
    let request_id: String
    let status: String
    let x: Double
    let y: Double
    let hit_invisible: Bool
    let node_count: Int?
    let nodes_json: String?
    let error: String?
}

private struct PaxDevSelectorQueryRequest: Codable {
    let request_id: String
    let kind: String
    let selector: String
}

private struct PaxDevSelectorQueryBridgeRequest: Codable {
    let selector: String
}

private struct PaxDevSelectorQueryResponse: Codable {
    let request_id: String
    let status: String
    let selector: String
    let node_count: Int?
    let nodes_json: String?
    let error: String?
}

private struct PaxDevReplaceNodeRequest: Codable {
    let request_id: String
    let kind: String
    let component_type_id: String
    let template_node_id: Int
    let subtemplate: String
}

private struct PaxDevReplaceNodeBridgeRequest: Codable {
    let component_type_id: String
    let template_node_id: Int
    let subtemplate: String
}

private struct PaxDevReplaceNodeBridgeResponse: Codable {
    let status: String
    let component_type_id: String
    let template_node_id: Int
    let reload_scope: String
    let reloaded_template_node_id: Int?
    let source_path: String?
    let error: String?
}

private struct PaxDevReplaceNodeResponse: Codable {
    let request_id: String
    let status: String
    let component_type_id: String
    let template_node_id: Int
    let reload_scope: String
    let reloaded_template_node_id: Int?
    let source_path: String?
    let error: String?
}

#if DEBUG
private enum PaxDebugLogicExecutionMode: String, Codable {
    case compiledArtifact = "compiled-artifact"
    case interpretedModule = "interpreted-module"
}

private struct PaxDebugArtifact: Codable {
    let kind: String
    let location: String
}

private struct PaxPrepareAppRevision: Codable {
    let logic_revision_id: String
    let execution_mode: PaxDebugLogicExecutionMode
    let artifact: PaxDebugArtifact
}

private struct PaxDevReloadLogicRequest: Codable {
    let request_id: String
    let kind: String
    let revision: PaxPrepareAppRevision
}

private struct PaxDevReloadLogicResponse: Codable {
    let request_id: String
    let status: String
    let logic_revision_id: String?
    let error: String?
}

private enum PaxAppRevisionActivationStatus: Int32 {
    case unknown = 0
    case preparing = 1
    case prepared = 2
    case committing = 3
    case committed = 4
    case rejected = 5
}

private enum PaxPendingLogicReloadPhase {
    case preflight(deadline: Date)
    case committing
}

private struct PendingPaxLogicReload {
    let api: LoadedPaxCartridgeAPI
    let engine: OpaquePointer
    let request: PaxDevReloadLogicRequest
    let responseDir: URL
    var phase: PaxPendingLogicReloadPhase
}
#endif

private struct PaxDevSessionRegistration: Codable {
    let session_id: String
    let platform: String
    let designtime: Bool
    let project_root: String?
    let session_dir: String?
    var app_pid: UInt32?
    let design_server_addr: String?
    let control_kind: String
    var location: String?
    let started_at_ms: UInt64
    var last_seen_ms: UInt64
}

private struct PendingPaxDevLookRequest {
    let request: PaxDevLookRequest
    var captures: [PaxDevCapture]
    var nextCaptureAt: Date
    let deadline: Date
    var captureScheduled: Bool
}

struct PaxViewMacos: View {

    let session: PaxHostSession

    var body: some View {
        ZStack {
            PaxCanvasViewRepresentable(session: session)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            NativeRenderingLayer(state: session.nativeState)
        }
        .ignoresSafeArea(.container, edges: session.overlaysTitlebar ? .top : [])
        .onAppear { registerFonts() }
    }

    func registerFonts() {

        for resourceURL in session.configuration.resourceDirectories {
        let fontFileExtensions: Set<String> = ["ttf", "otf"]

        let enumerator = FileManager.default.enumerator(
            at: resourceURL,
            includingPropertiesForKeys: nil,
            options: [.skipsHiddenFiles]
        )
        while let fileURL = enumerator?.nextObject() as? URL {
            let fileExtension = fileURL.pathExtension.lowercased()
            if fontFileExtensions.contains(fileExtension) {
                let fontDescriptors = CTFontManagerCreateFontDescriptorsFromURL(fileURL as CFURL) as? [CTFontDescriptor] ?? []
                if let fontDescriptor = fontDescriptors.first,
                   let postscriptName = CTFontDescriptorCopyAttribute(fontDescriptor, kCTFontNameAttribute) as? String,
                   let fontFamily = CTFontDescriptorCopyAttribute(fontDescriptor, kCTFontFamilyNameAttribute) as? String {
                    if !PaxFont.isFontRegistered(fontFamily: postscriptName) {
                        var errorRef: Unmanaged<CFError>?
                        if !CTFontManagerRegisterFontsForURL(fileURL as CFURL, .process, &errorRef) {
                            print("Error registering font: \(fontFamily) - PostScript name: \(postscriptName) - \(String(describing: errorRef))")
                        } else {
                            PaxFont.markFontRegistered(fontFamily: postscriptName)
                            PaxFont.markFontRegistered(fontFamily: fontFamily)
                        }
                    } else {
                        PaxFont.markFontRegistered(fontFamily: postscriptName)
                        PaxFont.markFontRegistered(fontFamily: fontFamily)
                        print("Font already registered: \(fontFamily) - PostScript name: \(postscriptName)")
                    }
                }
            }
        }
    }
    }


    struct PaxCanvasViewRepresentable: NSViewRepresentable {
        let session: PaxHostSession

        func makeNSView(context: Context) -> PaxCanvasViewMacos {
            PaxCanvasViewMacos(session: session)
        }

        func updateNSView(_ canvas: PaxCanvasViewMacos, context: Context) { }

        static func dismantleNSView(_ canvas: PaxCanvasViewMacos, coordinator: ()) {
            canvas.shutdown()
        }
    }


    class PaxCanvasViewMacos: PaxKeyboardView, NativeMessageHandling, PaxNativeInputOwner {

        let nativeState: PaxNativeHostState
        let runtime: PaxCartridgeRuntime
        private weak var hostSession: PaxHostSession?

        private var displayLink: CVDisplayLink?
        private var displayObservers: [(NotificationCenter, NSObjectProtocol)] = []
        private var windowCloseObserver: NSObjectProtocol?
        private var pressedPoint: NSPoint?
        private var lastLayoutSize: CGSize = .zero
        private var isShuttingDown = false
        private static var nextPropertyWakeToken: UInt64 = 1
        private static var propertyWakes: [UInt64: () -> Void] = [:]
        private var propertyWakeToken: UInt64?
        private var ownedEngine: OpaquePointer?

        private func installPropertyWaker(_ engine: OpaquePointer) {
            if let token = propertyWakeToken { Self.propertyWakes.removeValue(forKey: token) }
            let token = Self.nextPropertyWakeToken
            precondition(token < UInt64.max, "Pax wake identity space exhausted")
            Self.nextPropertyWakeToken += 1
            propertyWakeToken = token
            Self.propertyWakes[token] = { [weak self] in
                guard let self, !self.isShuttingDown, self.propertyWakeToken == token,
                    self.runtime.hasPendingProperties(self.hostSession?.engine) else { return }
                self.tick()
            }
            self.runtime.setPropertyWaker(engine, token: token) { token in
                // Resolve identity only on main; no worker owns an engine pointer.
                DispatchQueue.main.async { PaxViewMacos.PaxCanvasViewMacos.propertyWakes[token]?() }
            }
            self.runtime.activateApplication(engine)
            hostSession?.markReady { [weak self] in self?.shutdown() }
            if hostSession?.isStandalone == true { focusForKeyboardInput() }
        }
        #if DEBUG
        private var pendingLogicReload: PendingPaxLogicReload?
        #endif
        private let tickStateLock = NSLock()
        private var tickScheduled = false
        private let surfaceManager: SurfaceManager

        private let devSessionDir: URL?
        private let devRegistryFile: URL?
        private var pendingLookRequests: [String: PendingPaxDevLookRequest] = [:]
        private var lastDevPoll: Date = .distantPast
        private var lastDevHeartbeat: Date = .distantPast

        override var isFlipped: Bool { true }
        override var preservesContentDuringLiveResize: Bool { false }

        init(session: PaxHostSession) {
            self.devSessionDir = session.configuration.devSessionDirectory.map { URL(fileURLWithPath: $0, isDirectory: true) }
            self.devRegistryFile = session.configuration.devRegistryFile.map { URL(fileURLWithPath: $0) }
            self.hostSession = session
            self.nativeState = session.nativeState
            self.runtime = session.runtime
            self.surfaceManager = SurfaceManager(runtime: session.runtime, state: session.nativeState)
            super.init(frame: .zero)
            configureLayerBacking()
            installDisplayObservers()
            installNativeInterruptDispatcher()
            refreshDevSessionRegistrationIfNeeded(now: Date(), allowThrottle: false)
        }

        override func acceptsFirstMouse(for event: NSEvent?) -> Bool {
            true
        }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            installNativeInterruptDispatcher()
            window?.acceptsMouseMovedEvents = true
            window?.preservesContentDuringLiveResize = false
            if let observer = windowCloseObserver {
                NotificationCenter.default.removeObserver(observer)
                windowCloseObserver = nil
            }
            guard let window else {
                stopDisplayLink()
                return
            }
            windowCloseObserver = NotificationCenter.default.addObserver(
                forName: NSWindow.willCloseNotification, object: window, queue: .main
            ) { [weak self] _ in self?.shutdown() }
            resumeFrameDelivery()
        }

        override func layout() {
            super.layout()
            guard bounds.size != lastLayoutSize else { return }
            lastLayoutSize = bounds.size
            scheduleFrameTick()
        }

        required init?(coder: NSCoder) {
            fatalError("Use init(session:)")
        }

        private func configureLayerBacking() {
            wantsLayer = true
            layerContentsRedrawPolicy = .duringViewResize
            layer?.backgroundColor = NSColor.clear.cgColor
            layer?.isOpaque = false
            layer?.contentsGravity = .topLeft
            layer?.needsDisplayOnBoundsChange = true
            disablePaxLayerImplicitActions(layer)
        }

        private func installNativeInterruptDispatcher() {
            nativeState.dispatcher.requestKeyboardFocus = { [weak self] in self?.focusForKeyboardInput() }
            keyboardInterrupt = { [weak self] data in
                guard let self, !self.isShuttingDown, let engine = self.ownedEngine,
                      self.hostSession?.status == 2 else { return false }
                return data.withUnsafeBytes { bytes in
                    var buffer = InterruptBuffer(data_ptr: bytes.baseAddress!, length: UInt64(bytes.count))
                    return withUnsafePointer(to: &buffer) { self.runtime.interrupt(engine, $0) }
                }
            }
            nativeState.dispatcher.sendData = { [weak self] data in _ = self?.keyboardInterrupt?(data) }
            nativeState.dispatcher.wheelInterrupt = keyboardInterrupt
            nativeState.dispatcher.convertWindowPointToPax = { [weak self] point, window in
                guard let self else {
                    return nil
                }
                if let window, self.window !== window {
                    return nil
                }
                return self.convert(point, from: nil)
            }
        }

        private var requestAnimationFrameQueue: [() -> Void] = []

        private func processRequestAnimationFrameQueue() {
            let callbacks = requestAnimationFrameQueue
            requestAnimationFrameQueue.removeAll(keepingCapacity: true)
            for closure in callbacks {
                closure()
            }
        }

        func requestAnimationFrame(_ closure: @escaping () -> Void) {
            requestAnimationFrameQueue.append(closure)
        }

        private func installDisplayObservers() {
            let notifications: [(NotificationCenter, Notification.Name)] = [
                (.default, NSApplication.didBecomeActiveNotification),
                (.default, NSApplication.didChangeScreenParametersNotification),
                (NSWorkspace.shared.notificationCenter, NSWorkspace.didWakeNotification),
                (NSWorkspace.shared.notificationCenter, NSWorkspace.screensDidWakeNotification),
                (NSWorkspace.shared.notificationCenter, NSWorkspace.sessionDidBecomeActiveNotification),
            ]
            for (center, name) in notifications {
                let observer = center.addObserver(forName: name, object: nil, queue: .main) {
                    [weak self] _ in self?.resumeFrameDelivery()
                }
                displayObservers.append((center, observer))
            }
        }

        private func resumeFrameDelivery() {
            guard !isShuttingDown, window != nil else { return }
            if let displayLink, !CVDisplayLinkIsRunning(displayLink) {
                stopDisplayLink()
            }
            createDisplayLink()
            // A locked or sleeping display can reject CoreVideo startup. App
            // setup and the first frame must not depend on a display callback.
            scheduleFrameTick()
        }

        private func scheduleFrameTick() {
            tickStateLock.lock()
            let shouldSchedule = !isShuttingDown && !tickScheduled
            if shouldSchedule { tickScheduled = true }
            tickStateLock.unlock()
            guard shouldSchedule else { return }
            DispatchQueue.main.async { [weak self] in
                guard let self else { return }
                defer {
                    self.tickStateLock.lock()
                    self.tickScheduled = false
                    self.tickStateLock.unlock()
                }
                guard !self.isShuttingDown, self.window != nil else { return }
                autoreleasepool {
                    self.processRequestAnimationFrameQueue()
                    self.tick()
                }
            }
        }

        private func createDisplayLink() {
            guard !isShuttingDown, displayLink == nil else { return }
            var candidate: CVDisplayLink?
            let creationStatus = CVDisplayLinkCreateWithActiveCGDisplays(&candidate)
            guard creationStatus == kCVReturnSuccess, let candidate else {
                NSLog("Pax display clock unavailable (%d); retrying on display/session wake", creationStatus)
                return
            }
            let handlerStatus = CVDisplayLinkSetOutputHandler(candidate) { [weak self] (_, _, _, _, _) -> CVReturn in
                self?.scheduleFrameTick()
                return kCVReturnSuccess
            }
            guard handlerStatus == kCVReturnSuccess else {
                NSLog("Pax display clock callback failed (%d); retrying on display/session wake", handlerStatus)
                return
            }
            let startStatus = CVDisplayLinkStart(candidate)
            guard startStatus == kCVReturnSuccess else {
                CVDisplayLinkStop(candidate)
                NSLog("Pax display clock start failed (%d); retrying on display/session wake", startStatus)
                return
            }
            displayLink = candidate
        }

        private func stopDisplayLink() {
            guard let displayLink else {
                return
            }
            CVDisplayLinkStop(displayLink)
            self.displayLink = nil
        }

        fileprivate func shutdown() {
            guard !isShuttingDown else {
                return
            }
            endKeyboardInput()
            tickStateLock.lock()
            isShuttingDown = true
            tickStateLock.unlock()
            for (center, observer) in displayObservers { center.removeObserver(observer) }
            displayObservers.removeAll()
            if let observer = windowCloseObserver {
                NotificationCenter.default.removeObserver(observer)
                windowCloseObserver = nil
            }
            #if DEBUG
            if let pending = pendingLogicReload {
                if case .preflight = pending.phase {
                    _ = self.runtime.cancelAppRevisionActivation(
                        pending.api,
                        engineContainer: pending.engine,
                        logicRevisionId: pending.request.revision.logic_revision_id
                    )
                }
                pending.api.paxDeallocEngine(pending.engine)
                self.runtime.abandonPreparedAPI(pending.api)
                pendingLogicReload = nil
            }
            #endif
            tickStateLock.lock()
            tickScheduled = false
            tickStateLock.unlock()
            if let token = propertyWakeToken { Self.propertyWakes.removeValue(forKey: token) }
            propertyWakeToken = nil
            stopDisplayLink()
            // SwiftUI can discard sizing views before they adopt an engine.
            // A late dismantle belongs to this session, never its replacement.
            if ownedEngine != nil { hostSession?.close() }
            ownedEngine = nil
        }

        deinit {
            shutdown()
        }

        private func currentScale() -> CGFloat {
            window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 1.0
        }

        private func convertPaxDevWindowPixelPointToCanvas(x: Double, y: Double) -> CGPoint {
            guard let window else {
                return CGPoint(x: x, y: y)
            }
            let scale = max(currentScale(), 0.0001)
            let windowFrame = window.frame
            let screenPoint = NSPoint(
                x: windowFrame.minX + CGFloat(x) / scale,
                y: windowFrame.maxY - CGFloat(y) / scale
            )
            let windowPoint = window.convertPoint(fromScreen: screenPoint)
            return convert(windowPoint, from: nil)
        }


        private func tick() {
            guard !isShuttingDown, let hostSession,
                hostSession.status < 3 else { return }
            #if DEBUG
            defer { pollPendingLogicReloadIfNeeded() }
            #endif

            let scale = currentScale()
            let width = Float(bounds.width)
            let height = Float(bounds.height)

            guard let engineContainer = self.hostSession?.engine else { return }
            ownedEngine = engineContainer
            if propertyWakeToken == nil { installPropertyWaker(engineContainer) }

            // Publish native properties, occlusion masks and Metal drawables in
            // the same transaction, including during a subtree opacity fade.
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            defer { CATransaction.commit() }

            let nativeMessageQueue = self.runtime.tick(
                engineContainer,
                cgContext: nil,
                width: width,
                height: height,
                scale: Float(scale)
            )
            guard let nativeMessageQueue else {
                return
            }
            let queue = nativeMessageQueue.pointee
            let buffer = UnsafeBufferPointer<UInt8>(start: queue.data_ptr!, count: Int(queue.length))
            processNativeMessageQueueData(Data(buffer: buffer))
            self.runtime.deallocMessageQueue(nativeMessageQueue)
            // A collapsed region still delivers UI work and reaches Ready. It
            // has no drawable surface until its host gives it nonzero bounds.
            guard width > 0, height > 0 else { return }
            surfaceManager.sync(
                engineContainer: engineContainer,
                rootView: self,
                scale: scale
            )
            self.runtime.render(engineContainer)
            processDevRequestsIfNeeded()
        }

        func handleNavigate(patch: NavigationPatchMessage) {
            if patch.target == "current", dispatchVirtualRouteNavigation(to: patch.url, dispatcher: nativeState.dispatcher) {
                return
            }
            guard let url = URL(string: patch.url) else {
                return
            }
            NSWorkspace.shared.open(url)
        }

        private func measureTextElement(_ textElement: TextElement) -> CGSize {
            let attributed: AttributedString
            if textElement.markdown {
                attributed = (try? AttributedString(
                    markdown: textElement.content,
                    options: AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
                )) ?? AttributedString(textElement.content)
            } else {
                attributed = AttributedString(textElement.content)
            }
            guard self.hostSession?.engine != nil else {
                return .zero
            }

            let nsAttributed = NSMutableAttributedString(attributedString: NSAttributedString(attributed))
            let paragraph = NSMutableParagraphStyle()
            switch textElement.textStyle.alignmentMultiline {
            case .center:
                paragraph.alignment = .center
            case .trailing:
                paragraph.alignment = .right
            default:
                paragraph.alignment = .left
            }

            let fullRange = NSRange(location: 0, length: nsAttributed.length)
            nsAttributed.addAttribute(
                .font,
                value: textElement.textStyle.font.getNSFont(size: textElement.textStyle.font_size),
                range: fullRange
            )
            nsAttributed.addAttribute(
                .foregroundColor,
                value: NSColor(textElement.textStyle.fill),
                range: fullRange
            )
            nsAttributed.addAttribute(.paragraphStyle, value: paragraph, range: fullRange)

            let constraint = CGSize(
                width: textElement.size_x >= 0 ? CGFloat(textElement.size_x) : CGFloat.greatestFiniteMagnitude,
                height: textElement.size_y >= 0 ? CGFloat(textElement.size_y) : CGFloat.greatestFiniteMagnitude
            )
            let measured = nsAttributed.boundingRect(
                with: constraint,
                options: [.usesLineFragmentOrigin, .usesFontLeading]
            ).integral
            return CGSize(width: ceil(measured.width), height: ceil(measured.height))
        }

        private func respondToTextMeasurementRequest(_ textElement: TextElement, generation: UInt64) {
            let measuredSize = measureTextElement(textElement)
            textElement.lastMeasuredSize = measuredSize
            if textElements.elements[textElement.id] === textElement {
                recomputeResolvedMask(for: textElement)
            }
            dispatchTextMeasurementResponse(
                id: textElement.id,
                generation: generation,
                width: Double(measuredSize.width),
                height: Double(measuredSize.height),
                dispatcher: nativeState.dispatcher
            )
        }

        func didUpdateTextElement(_ textElement: TextElement, measureGeneration: UInt64?) {
            guard let measureGeneration else {
                return
            }
            respondToTextMeasurementRequest(textElement, generation: measureGeneration)
        }

//        let buffer = try! FlexBufferBuilder.encodeMap { builder in
//            builder.add("id_chain", patch.id_chain)
//            builder.addVector("image_data") { imageBuilder in
//                for byte in imageData {
//                    imageBuilder.add(Int(byte))
//                }
//            }
//        }

        func printAllFilesInBundle() {
            let bundleURL = Bundle.main.bundleURL

            do {
                let resourceURLs = try FileManager.default.contentsOfDirectory(at: bundleURL, includingPropertiesForKeys: nil, options: [])
                for url in resourceURLs {
                    print(url.lastPathComponent)
                }
            } catch {
                print("Error: \(error)")
            }
        }


        func meshAssetURL(_ relative: String) -> URL? {
            guard let roots = hostSession?.configuration.resourceDirectories else { return nil }
            for root in roots {
                for directory in [root.appendingPathComponent("MeshAssets"), root] {
                    let file = directory.appendingPathComponent(relative)
                    if FileManager.default.fileExists(atPath: file.path) { return file }
                }
            }
            return nil
        }

        func handleImageLoad(patch: ImageLoadPatch) {
            do {
                guard let engine = hostSession?.engine, let fullPatchPath = patch.path, let imageURL = hostSession?.configuration.imageURL(fullPatchPath) else {
                    throw NSError(domain: "PaxResources", code: 100,
                        userInfo: [NSLocalizedDescriptionKey: "Image file not found in Pax resources"])
                }

                guard let image = NSImage(contentsOf: imageURL) else {
                    throw NSError(domain: "", code: 101, userInfo: [NSLocalizedDescriptionKey : "Could not create NSImage from data"])
                }

                guard let cgImage = image.cgImage(forProposedRect: nil, context: nil, hints: nil) else {
                    throw NSError(domain: "", code: 102, userInfo: [NSLocalizedDescriptionKey : "Could not create CGImage from NSImage"])
                }

                let width = cgImage.width
                let height = cgImage.height
                let bitsPerComponent = cgImage.bitsPerComponent
                let bytesPerRow = cgImage.bytesPerRow
                let totalBytes = height * bytesPerRow

                let colorSpace = CGColorSpaceCreateDeviceRGB()
                let bitmapInfo = CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue

                guard let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: bitsPerComponent, bytesPerRow: bytesPerRow, space: colorSpace, bitmapInfo: bitmapInfo) else {
                    throw NSError(domain: "", code: 103, userInfo: [NSLocalizedDescriptionKey : "Could not create CGContext"])
                }

                context.draw(cgImage, in: CGRect(x: 0, y: 0, width: width, height: height))

                guard let data = context.data else {
                    throw NSError(domain: "", code: 104, userInfo: [NSLocalizedDescriptionKey : "Could not retrieve pixel data from context"])
                }

                let byteBuffer = data.assumingMemoryBound(to: UInt8.self)
                let raw_pointer_uint = Int(bitPattern: byteBuffer)

                let buffer = try! FlexBufferBuilder.encodeMap { builder in
                    builder.addMapWithStringKey("Image") { imageBuilder in
                        imageBuilder.addMapWithStringKey("Reference") { referenceBuilder in
                            referenceBuilder.addWithStringKey("id", Int(patch.id))
                            referenceBuilder.addStringWithStringKey("path", fullPatchPath)
                            referenceBuilder.addWithStringKey("image_data", raw_pointer_uint)
                            referenceBuilder.addWithStringKey("image_data_length", Int(totalBytes))
                            referenceBuilder.addWithStringKey("width", Int(width))
                            referenceBuilder.addWithStringKey("height", Int(height))
                        }
                    }
                }

                buffer.data.withUnsafeBytes { ptr in
                    var ffi_container = InterruptBuffer(data_ptr: ptr.baseAddress!, length: UInt64(ptr.count))
                    _ = withUnsafePointer(to: &ffi_container) { ffi_container_ptr in
                        self.runtime.interrupt(
                            engine,
                            ffi_container_ptr
                        )
                    }
                }
            } catch {
                print("Failed to load image data: \(error)")
            }
        }
        func handleScreenshot(patch: ScreenshotPatch) {
            DispatchQueue.main.async { [weak self] in
                self?.sendScreenshotInterrupt(id: patch.id)
            }
        }

        private func processDevRequestsIfNeeded() {
            guard let devSessionDir = devSessionDir else {
                return
            }

            let now = Date()
            if now.timeIntervalSince(lastDevPoll) >= 0.1 {
                loadPaxDevRequests(from: devSessionDir)
                lastDevPoll = now
            }
            updateDevSessionHeartbeatIfNeeded(now: now)
            scheduleDueLookCaptures()
        }

        private func updateDevSessionHeartbeatIfNeeded(now: Date) {
            refreshDevSessionRegistrationIfNeeded(now: now, allowThrottle: true)
        }

        private func refreshDevSessionRegistrationIfNeeded(now: Date, allowThrottle: Bool) {
            guard let devRegistryFile = devRegistryFile else {
                return
            }
            if allowThrottle && now.timeIntervalSince(lastDevHeartbeat) < 1.0 {
                return
            }

            do {
                let registryData = try Data(contentsOf: devRegistryFile)
                var session = try JSONDecoder().decode(PaxDevSessionRegistration.self, from: registryData)
                let appPid = UInt32(ProcessInfo.processInfo.processIdentifier)
                session.app_pid = appPid
                session.location = "local-window pid:\(appPid)"
                session.last_seen_ms = nowMs()
                let encoder = JSONEncoder()
                encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
                let encoded = try encoder.encode(session)
                try atomicWrite(encoded, to: devRegistryFile)
                lastDevHeartbeat = now
            } catch {
                print("Failed to update dev session heartbeat: \(error)")
            }
        }

        private func loadPaxDevRequests(from sessionDir: URL) {
            let requestsDir = sessionDir.appendingPathComponent("requests", isDirectory: true)
            let responseDir = sessionDir.appendingPathComponent("responses", isDirectory: true)
            do {
                let requestFiles = try FileManager.default.contentsOfDirectory(
                    at: requestsDir,
                    includingPropertiesForKeys: nil,
                    options: [.skipsHiddenFiles]
                )
                for requestFile in requestFiles where requestFile.pathExtension == "json" {
                    let requestId = requestFile.deletingPathExtension().lastPathComponent
                    if pendingLookRequests[requestId] != nil {
                        try? FileManager.default.removeItem(at: requestFile)
                        continue
                    }

                    do {
                        let requestData = try Data(contentsOf: requestFile)
                        let envelope = try JSONDecoder().decode(PaxDevRequestEnvelope.self, from: requestData)
                        try? FileManager.default.removeItem(at: requestFile)
                        switch envelope.kind {
                        case "look", "thumbnail":
                            let request = try JSONDecoder().decode(PaxDevLookRequest.self, from: requestData)
                            let duration = TimeInterval(request.duration_ms) / 1000.0
                            pendingLookRequests[request.request_id] = PendingPaxDevLookRequest(
                                request: request,
                                captures: [],
                                nextCaptureAt: Date(),
                                deadline: Date().addingTimeInterval(duration),
                                captureScheduled: false
                            )
                        case "inspect-tree":
                            let request = try JSONDecoder().decode(PaxDevInspectTreeRequest.self, from: requestData)
                            try performInspectTree(request: request, responseDir: responseDir)
                        case "ray-cast":
                            let request = try JSONDecoder().decode(PaxDevRayCastRequest.self, from: requestData)
                            try performRayCast(request: request, responseDir: responseDir)
                        case "selector-query":
                            let request = try JSONDecoder().decode(PaxDevSelectorQueryRequest.self, from: requestData)
                            try performSelectorQuery(request: request, responseDir: responseDir)
                        case "replace-node":
                            let request = try JSONDecoder().decode(PaxDevReplaceNodeRequest.self, from: requestData)
                            try performReplaceNode(request: request, responseDir: responseDir)
                        #if DEBUG
                        case "reload-logic":
                            let request = try JSONDecoder().decode(PaxDevReloadLogicRequest.self, from: requestData)
                            performReloadLogic(request: request, responseDir: responseDir)
                        #endif
                        default:
                            try writePaxDevErrorResponse(
                                requestId: envelope.request_id,
                                error: "unsupported dev request kind: \(envelope.kind)",
                                to: responseDir
                            )
                        }
                    } catch {
                        try writePaxDevErrorResponse(
                            requestId: requestId,
                            error: "failed to decode dev request: \(error.localizedDescription)",
                            to: responseDir
                        )
                        try? FileManager.default.removeItem(at: requestFile)
                    }
                }
            } catch {
                print("Failed to poll dev requests: \(error)")
            }
        }

        private func scheduleDueLookCaptures() {
            let now = Date()
            let requestIds = Array(pendingLookRequests.keys)
            for requestId in requestIds {
                guard var pending = pendingLookRequests[requestId] else {
                    continue
                }
                if pending.captureScheduled || pending.nextCaptureAt > now {
                    continue
                }
                pending.captureScheduled = true
                pendingLookRequests[requestId] = pending
                DispatchQueue.main.async { [weak self] in
                    self?.performLookCapture(requestId: requestId)
                }
            }
        }

        private func performLookCapture(requestId: String) {
            guard var pending = pendingLookRequests[requestId] else {
                return
            }
            pending.captureScheduled = false

            do {
                let capture = try capturePaxDevLookFrame(for: pending.request, captureIndex: pending.captures.count)
                pending.captures.append(capture)
                let now = Date()

                if pending.request.period_ms == 0 || now >= pending.deadline {
                    pendingLookRequests.removeValue(forKey: requestId)
                    try writePaxDevResponse(
                        PaxDevLookResponse(
                            request_id: requestId,
                            status: "ok",
                            captures: pending.captures,
                            error: nil
                        ),
                        requestId: requestId,
                        to: devSessionDir!.appendingPathComponent("responses", isDirectory: true)
                    )
                } else {
                    pending.nextCaptureAt = now.addingTimeInterval(TimeInterval(pending.request.period_ms) / 1000.0)
                    pendingLookRequests[requestId] = pending
                }
            } catch {
                pendingLookRequests.removeValue(forKey: requestId)
                do {
                    try writePaxDevResponse(
                        PaxDevLookResponse(
                            request_id: requestId,
                            status: "error",
                            captures: pending.captures,
                            error: error.localizedDescription
                        ),
                        requestId: requestId,
                        to: devSessionDir!.appendingPathComponent("responses", isDirectory: true)
                    )
                } catch {
                    print("Failed to write dev error response: \(error)")
                }
            }
        }

        private func capturePaxDevLookFrame(for request: PaxDevLookRequest, captureIndex: Int) throws -> PaxDevCapture {
            if let deadline = request.thumbnail_expires_at_ms, nowMs() >= deadline {
                throw NSError(domain: "Pax", code: 222, userInfo: [NSLocalizedDescriptionKey: "Thumbnail request expired"])
            }
            let bitmap = request.kind == "thumbnail"
                ? try captureProjectThumbnail()
                : try captureWindowBitmap(scale: CGFloat(request.scale))
            let outputDir = URL(fileURLWithPath: request.output_dir, isDirectory: true)
            if request.kind != "thumbnail" {
                try FileManager.default.createDirectory(at: outputDir, withIntermediateDirectories: true)
            }
            let fileExtension = request.format.lowercased() == "jpeg" ? "jpg" : "png"
            let filename = String(format: "%04d", captureIndex) + "." + fileExtension
            let fileURL = outputDir.appendingPathComponent(filename)
            try writeBitmap(bitmap, to: fileURL, format: request.format.lowercased(), quality: request.quality)
            return PaxDevCapture(
                path: fileURL.path,
                width: bitmap.pixelsWide,
                height: bitmap.pixelsHigh,
                captured_at_ms: nowMs()
            )
        }

        private func performInspectTree(request: PaxDevInspectTreeRequest, responseDir: URL) throws {
            guard let engineContainer = self.hostSession?.engine else {
                throw NSError(domain: "", code: 208, userInfo: [NSLocalizedDescriptionKey: "Pax engine is not initialized"])
            }

            guard let payloadQueue = self.runtime.designtimeInspectTree(
                engineContainer,
                maxDepth: Int64(request.max_depth ?? -1)
            ) else {
                throw NSError(domain: "", code: 209, userInfo: [NSLocalizedDescriptionKey: "inspect tree returned no payload"])
            }
            defer { self.runtime.deallocMessageQueue(payloadQueue) }

            let queue = payloadQueue.pointee
            let buffer = UnsafeBufferPointer<UInt8>(start: queue.data_ptr!, count: Int(queue.length))
            let payloadData = Data(buffer: buffer)
            let payload = try JSONDecoder().decode(PaxDevInspectTreePayload.self, from: payloadData)
            try writePaxDevResponse(
                PaxDevInspectTreeResponse(
                    request_id: request.request_id,
                    status: payload.status,
                    node_count: payload.node_count,
                    tree_json: payload.tree_json,
                    error: payload.error
                ),
                requestId: request.request_id,
                to: responseDir
            )
        }

        private func performRayCast(request: PaxDevRayCastRequest, responseDir: URL) throws {
            guard let engineContainer = self.hostSession?.engine else {
                throw NSError(domain: "", code: 213, userInfo: [NSLocalizedDescriptionKey: "Pax engine is not initialized"])
            }

            let canvasPoint = convertPaxDevWindowPixelPointToCanvas(x: request.x, y: request.y)
            let bridgeRequest = PaxDevRayCastBridgeRequest(
                x: Double(canvasPoint.x),
                y: Double(canvasPoint.y),
                hit_invisible: request.hit_invisible
            )
            let bridgeRequestData = try JSONEncoder().encode(bridgeRequest)

            let responseQueue: UnsafeMutablePointer<NativeMessageQueue>? = try bridgeRequestData.withUnsafeBytes { rawBuffer in
                guard let baseAddress = rawBuffer.baseAddress else {
                    throw NSError(domain: "", code: 214, userInfo: [NSLocalizedDescriptionKey: "ray-cast request payload was empty"])
                }
                var ffiBuffer = InterruptBuffer(data_ptr: baseAddress, length: UInt64(rawBuffer.count))
                return withUnsafePointer(to: &ffiBuffer) { ffiBufferPtr in
                    self.runtime.designtimeRayCast(engineContainer, request: ffiBufferPtr)
                }
            }

            guard let responseQueue else {
                throw NSError(domain: "", code: 215, userInfo: [NSLocalizedDescriptionKey: "ray-cast returned no payload"])
            }
            defer { self.runtime.deallocMessageQueue(responseQueue) }

            let queue = responseQueue.pointee
            let buffer = UnsafeBufferPointer<UInt8>(start: queue.data_ptr!, count: Int(queue.length))
            let payloadData = Data(buffer: buffer)
            let payload = try JSONDecoder().decode(PaxDevNodeListPayload.self, from: payloadData)
            try writePaxDevResponse(
                PaxDevRayCastResponse(
                    request_id: request.request_id,
                    status: payload.status,
                    x: request.x,
                    y: request.y,
                    hit_invisible: request.hit_invisible,
                    node_count: payload.node_count,
                    nodes_json: payload.nodes_json,
                    error: payload.error
                ),
                requestId: request.request_id,
                to: responseDir
            )
        }

        private func performSelectorQuery(request: PaxDevSelectorQueryRequest, responseDir: URL) throws {
            guard let engineContainer = self.hostSession?.engine else {
                throw NSError(domain: "", code: 216, userInfo: [NSLocalizedDescriptionKey: "Pax engine is not initialized"])
            }

            let bridgeRequest = PaxDevSelectorQueryBridgeRequest(selector: request.selector)
            let bridgeRequestData = try JSONEncoder().encode(bridgeRequest)

            let responseQueue: UnsafeMutablePointer<NativeMessageQueue>? = try bridgeRequestData.withUnsafeBytes { rawBuffer in
                guard let baseAddress = rawBuffer.baseAddress else {
                    throw NSError(domain: "", code: 217, userInfo: [NSLocalizedDescriptionKey: "selector request payload was empty"])
                }
                var ffiBuffer = InterruptBuffer(data_ptr: baseAddress, length: UInt64(rawBuffer.count))
                return withUnsafePointer(to: &ffiBuffer) { ffiBufferPtr in
                    self.runtime.designtimeSelectorQuery(engineContainer, request: ffiBufferPtr)
                }
            }

            guard let responseQueue else {
                throw NSError(domain: "", code: 218, userInfo: [NSLocalizedDescriptionKey: "selector returned no payload"])
            }
            defer { self.runtime.deallocMessageQueue(responseQueue) }

            let queue = responseQueue.pointee
            let buffer = UnsafeBufferPointer<UInt8>(start: queue.data_ptr!, count: Int(queue.length))
            let payloadData = Data(buffer: buffer)
            let payload = try JSONDecoder().decode(PaxDevNodeListPayload.self, from: payloadData)
            try writePaxDevResponse(
                PaxDevSelectorQueryResponse(
                    request_id: request.request_id,
                    status: payload.status,
                    selector: request.selector,
                    node_count: payload.node_count,
                    nodes_json: payload.nodes_json,
                    error: payload.error
                ),
                requestId: request.request_id,
                to: responseDir
            )
        }

        private func performReplaceNode(request: PaxDevReplaceNodeRequest, responseDir: URL) throws {
            guard let engineContainer = self.hostSession?.engine else {
                throw NSError(domain: "", code: 210, userInfo: [NSLocalizedDescriptionKey: "Pax engine is not initialized"])
            }

            let bridgeRequest = PaxDevReplaceNodeBridgeRequest(
                component_type_id: request.component_type_id,
                template_node_id: request.template_node_id,
                subtemplate: request.subtemplate
            )
            let bridgeRequestData = try JSONEncoder().encode(bridgeRequest)

            let responseQueue: UnsafeMutablePointer<NativeMessageQueue>? = try bridgeRequestData.withUnsafeBytes { rawBuffer in
                guard let baseAddress = rawBuffer.baseAddress else {
                    throw NSError(domain: "", code: 211, userInfo: [NSLocalizedDescriptionKey: "replace-node request payload was empty"])
                }
                var ffiBuffer = InterruptBuffer(data_ptr: baseAddress, length: UInt64(rawBuffer.count))
                return withUnsafePointer(to: &ffiBuffer) { ffiBufferPtr in
                    self.runtime.designtimeReplaceNode(engineContainer, request: ffiBufferPtr)
                }
            }

            guard let responseQueue else {
                throw NSError(domain: "", code: 212, userInfo: [NSLocalizedDescriptionKey: "replace-node returned no payload"])
            }
            defer { self.runtime.deallocMessageQueue(responseQueue) }

            let queue = responseQueue.pointee
            let buffer = UnsafeBufferPointer<UInt8>(start: queue.data_ptr!, count: Int(queue.length))
            let payloadData = Data(buffer: buffer)
            let payload = try JSONDecoder().decode(PaxDevReplaceNodeBridgeResponse.self, from: payloadData)
            try writePaxDevResponse(
                PaxDevReplaceNodeResponse(
                    request_id: request.request_id,
                    status: payload.status,
                    component_type_id: payload.component_type_id,
                    template_node_id: payload.template_node_id,
                    reload_scope: payload.reload_scope,
                    reloaded_template_node_id: payload.reloaded_template_node_id,
                    source_path: payload.source_path,
                    error: payload.error
                ),
                requestId: request.request_id,
                to: responseDir
            )
        }

        #if DEBUG
        private func performReloadLogic(request: PaxDevReloadLogicRequest, responseDir: URL) {
            let logicRevisionId = request.revision.logic_revision_id
            let runtime = self.runtime
            var candidateAPI: LoadedPaxCartridgeAPI?
            var candidateEngine: OpaquePointer?

            do {
                guard pendingLogicReload == nil else {
                    throw NSError(
                        domain: "PaxCartridgeRuntime",
                        code: 218,
                        userInfo: [NSLocalizedDescriptionKey: "A Pax logic revision is already being activated"]
                    )
                }
                guard request.revision.execution_mode == .compiledArtifact else {
                    throw NSError(
                        domain: "PaxCartridgeRuntime",
                        code: 219,
                        userInfo: [NSLocalizedDescriptionKey: "macOS does not support interpreted-module activation yet"]
                    )
                }
                guard request.revision.artifact.kind == "macos-dylib" else {
                    throw NSError(
                        domain: "PaxCartridgeRuntime",
                        code: 220,
                        userInfo: [NSLocalizedDescriptionKey: "Unsupported macOS reload artifact kind: \(request.revision.artifact.kind)"]
                    )
                }
                guard bounds.width > 0, bounds.height > 0 else {
                    throw NSError(
                        domain: "PaxCartridgeRuntime",
                        code: 221,
                        userInfo: [NSLocalizedDescriptionKey: "Cannot reload while the Pax view has no size"]
                    )
                }

                let prepared = try runtime.prepareReload(from: request.revision.artifact.location)
                candidateAPI = prepared

                guard let reloadedEngine = prepared.paxInit(Float(bounds.width), Float(bounds.height)) else {
                    throw NSError(
                        domain: "PaxCartridgeRuntime",
                        code: 222,
                        userInfo: [NSLocalizedDescriptionKey: "Reloaded Pax cartridge failed to initialize"]
                    )
                }
                candidateEngine = reloadedEngine
                guard runtime.primeAppRevision(
                    prepared,
                    engineContainer: reloadedEngine,
                    logicRevisionId: logicRevisionId
                ) else {
                    throw NSError(
                        domain: "PaxCartridgeRuntime",
                        code: 223,
                        userInfo: [NSLocalizedDescriptionKey: "Reloaded Pax cartridge rejected logic revision \(logicRevisionId)"]
                    )
                }
                guard runtime.requestAppRevisionActivation(
                    prepared,
                    engineContainer: reloadedEngine,
                    logicRevisionId: logicRevisionId
                ) else {
                    throw NSError(
                        domain: "PaxCartridgeRuntime",
                        code: 224,
                        userInfo: [NSLocalizedDescriptionKey: "Could not start activation preflight for Pax logic revision \(logicRevisionId)"]
                    )
                }

                pendingLogicReload = PendingPaxLogicReload(
                    api: prepared,
                    engine: reloadedEngine,
                    request: request,
                    responseDir: responseDir,
                    phase: .preflight(deadline: Date().addingTimeInterval(15.0))
                )
                candidateAPI = nil
                candidateEngine = nil
            } catch {
                if let candidateEngine, let candidateAPI {
                    candidateAPI.paxDeallocEngine(candidateEngine)
                }
                if let candidateAPI {
                    runtime.abandonPreparedAPI(candidateAPI)
                }
                writeReloadLogicResponse(
                    requestId: request.request_id,
                    logicRevisionId: logicRevisionId,
                    status: "error",
                    error: error.localizedDescription,
                    responseDir: responseDir
                )
            }
        }

        private func pollPendingLogicReloadIfNeeded() {
            guard var pending = pendingLogicReload else {
                return
            }
            let runtime = self.runtime
            let logicRevisionId = pending.request.revision.logic_revision_id
            let rawStatus = runtime.pollAppRevisionActivation(
                pending.api,
                engineContainer: pending.engine,
                logicRevisionId: logicRevisionId
            )
            let status = PaxAppRevisionActivationStatus(rawValue: rawStatus) ?? .unknown

            switch pending.phase {
            case .preflight(let deadline):
                switch status {
                case .prepared:
                    guard runtime.activateAppRevision(
                        pending.api,
                        engineContainer: pending.engine,
                        logicRevisionId: logicRevisionId
                    ) else {
                        failPendingLogicReload(
                            "Could not start final commit for Pax logic revision \(logicRevisionId)",
                            cancelPreflight: true
                        )
                        return
                    }
                    pending.phase = .committing
                    pendingLogicReload = pending
                case .committing:
                    pending.phase = .committing
                    pendingLogicReload = pending
                case .committed:
                    completePendingLogicReload()
                case .rejected:
                    failPendingLogicReload(
                        "Design server rejected Pax logic revision \(logicRevisionId)",
                        cancelPreflight: false
                    )
                case .unknown, .preparing:
                    if Date() >= deadline {
                        failPendingLogicReload(
                            "Timed out validating Pax logic revision \(logicRevisionId)",
                            cancelPreflight: true
                        )
                    }
                }
            case .committing:
                // No timeout or cancellation is legal after final commit starts:
                // the server may have committed immediately before a disconnect.
                switch status {
                case .committed:
                    completePendingLogicReload()
                case .rejected:
                    failPendingLogicReload(
                        "Design server rejected final commit for Pax logic revision \(logicRevisionId)",
                        cancelPreflight: false
                    )
                case .unknown, .preparing, .prepared, .committing:
                    break
                }
            }
        }

        private func completePendingLogicReload() {
            guard let pending = pendingLogicReload else {
                return
            }
            pendingLogicReload = nil
            let runtime = self.runtime
            let previousEngine = self.hostSession?.engine
            self.hostSession?.engine = nil
            surfaceManager.reset()
            nativeState.clear()

            // Runtime still points at the old API, so deallocate the old engine
            // before making the already-committed candidate current.
            if let previousEngine {
                runtime.shutdownForReplacement(previousEngine)
                runtime.deallocEngine(previousEngine)
            }
            runtime.activatePreparedAPI(pending.api)
            self.hostSession?.engine = pending.engine
            ownedEngine = pending.engine
            installPropertyWaker(pending.engine)

            writeReloadLogicResponse(
                requestId: pending.request.request_id,
                logicRevisionId: pending.request.revision.logic_revision_id,
                status: "ok",
                error: nil,
                responseDir: pending.responseDir
            )
        }

        private func failPendingLogicReload(_ error: String, cancelPreflight: Bool) {
            guard let pending = pendingLogicReload else {
                return
            }
            pendingLogicReload = nil
            let runtime = self.runtime
            let logicRevisionId = pending.request.revision.logic_revision_id
            if cancelPreflight {
                _ = runtime.cancelAppRevisionActivation(
                    pending.api,
                    engineContainer: pending.engine,
                    logicRevisionId: logicRevisionId
                )
            }
            pending.api.paxDeallocEngine(pending.engine)
            runtime.abandonPreparedAPI(pending.api)
            writeReloadLogicResponse(
                requestId: pending.request.request_id,
                logicRevisionId: logicRevisionId,
                status: "error",
                error: error,
                responseDir: pending.responseDir
            )
        }

        private func writeReloadLogicResponse(
            requestId: String,
            logicRevisionId: String,
            status: String,
            error: String?,
            responseDir: URL
        ) {
            do {
                try writePaxDevResponse(
                    PaxDevReloadLogicResponse(
                        request_id: requestId,
                        status: status,
                        logic_revision_id: logicRevisionId,
                        error: error
                    ),
                    requestId: requestId,
                    to: responseDir
                )
            } catch {
                print("Failed to write Pax logic revision response: \(error)")
            }
        }
        #endif

        private func sendScreenshotInterrupt(id: UInt32) {
            do {
                let bitmap = try captureWindowBitmap(scale: 1.0)
                let (rgbaData, width, height) = try rgbaData(from: bitmap)
                try rgbaData.withUnsafeBytes { dataPtr in
                    guard let baseAddress = dataPtr.baseAddress else {
                        throw NSError(domain: "", code: 200, userInfo: [NSLocalizedDescriptionKey: "Could not access screenshot bytes"])
                    }
                    let rawPointerUInt = Int(bitPattern: baseAddress)
                    let buffer = try FlexBufferBuilder.encode(
                        ["Screenshot": ["Reference": [
                            "id": Int(id),
                            "path": "",
                            "image_data": rawPointerUInt,
                            "image_data_length": rgbaData.count,
                            "width": width,
                            "height": height,
                        ] as FlxbValueMap] as FlxbValueMap] as FlxbValueMap
                    )
                    buffer.data.withUnsafeBytes { ptr in
                        var ffiContainer = InterruptBuffer(data_ptr: ptr.baseAddress!, length: UInt64(ptr.count))
                        guard let engineContainer = self.hostSession?.engine else {
                            return
                        }
                        _ = withUnsafePointer(to: &ffiContainer) { ffiContainerPtr in
                            self.runtime.interrupt(engineContainer, ffiContainerPtr)
                        }
                    }
                }
            } catch {
                print("Failed to capture screenshot: \(error)")
            }
        }

        private func captureWindowBitmap(scale: CGFloat) throws -> NSBitmapImageRep {
            if let bitmap = try captureCompositedWindowBitmap(scale: scale) {
                return bitmap
            }
            return try captureViewCachedBitmap(scale: scale)
        }

        private func captureProjectThumbnail() throws -> NSBitmapImageRep {
            let unavailable = NSError(domain: "Pax", code: 221, userInfo: [
                NSLocalizedDescriptionKey: "The project viewport is not visible for capture."
            ])
            guard let window, window.occlusionState.contains(.visible), paxAllowsProjectThumbnail,
                  let content = window.contentView, let contentLayer = content.layer, let layer,
                  let desktopTop = NSScreen.screens.first?.frame.maxY,
                  !visibleRect.isEmpty else { throw unavailable }
            // InlineFrame placement uses layer transforms. Map the guest into window
            // coordinates through that same layer tree before asking the compositor.
            let inContent = layer.convert(visibleRect.intersection(bounds), to: contentLayer)
                .intersection(content.bounds)
            guard inContent.width >= 1, inContent.height >= 1 else { throw unavailable }
            let onScreen = window.convertToScreen(content.convert(inContent, to: nil))
            let captureRect = CGRect(x: onScreen.minX, y: desktopTop - onScreen.maxY,
                                     width: onScreen.width, height: onScreen.height)
            guard let image = CGWindowListCreateImage(captureRect, .optionIncludingWindow,
                CGWindowID(window.windowNumber), [.boundsIgnoreFraming, .nominalResolution]) else { throw unavailable }
            let scale = min(1, 320.0 / CGFloat(max(image.width, image.height)))
            return try bitmapImageRep(from: image, scale: scale)
        }

        private func captureCompositedWindowBitmap(scale: CGFloat) throws -> NSBitmapImageRep? {
            guard let window else {
                return nil
            }

            let windowNumber = CGWindowID(window.windowNumber)
            let imageBounds = CGRect.null
            let imageOptions: CGWindowImageOption = [.bestResolution, .boundsIgnoreFraming]

            guard let cgImage = CGWindowListCreateImage(
                imageBounds,
                .optionIncludingWindow,
                windowNumber,
                imageOptions
            ) else {
                return nil
            }

            return try bitmapImageRep(from: cgImage, scale: scale)
        }

        private func captureViewCachedBitmap(scale: CGFloat) throws -> NSBitmapImageRep {
            guard let rootView = self.window?.contentView else {
                throw NSError(domain: "", code: 201, userInfo: [NSLocalizedDescriptionKey: "Window content view is unavailable"])
            }
            rootView.layoutSubtreeIfNeeded()
            rootView.displayIfNeededIgnoringOpacity()

            let bounds = rootView.bounds
            guard let baseBitmap = rootView.bitmapImageRepForCachingDisplay(in: bounds) else {
                throw NSError(domain: "", code: 202, userInfo: [NSLocalizedDescriptionKey: "Could not allocate bitmap representation"])
            }
            guard let graphicsContext = NSGraphicsContext(bitmapImageRep: baseBitmap) else {
                throw NSError(domain: "", code: 210, userInfo: [NSLocalizedDescriptionKey: "Could not create bitmap graphics context"])
            }

            NSGraphicsContext.saveGraphicsState()
            defer { NSGraphicsContext.restoreGraphicsState() }
            rootView.displayIgnoringOpacity(bounds, in: graphicsContext)

            return try scaleBitmap(baseBitmap, scale: scale)
        }

        private func bitmapImageRep(from cgImage: CGImage, scale: CGFloat) throws -> NSBitmapImageRep {
            let width = cgImage.width
            let height = cgImage.height
            guard let bitmap = NSBitmapImageRep(
                bitmapDataPlanes: nil,
                pixelsWide: width,
                pixelsHigh: height,
                bitsPerSample: 8,
                samplesPerPixel: 4,
                hasAlpha: true,
                isPlanar: false,
                colorSpaceName: .deviceRGB,
                bytesPerRow: width * 4,
                bitsPerPixel: 32
            ) else {
                throw NSError(domain: "", code: 211, userInfo: [NSLocalizedDescriptionKey: "Could not allocate window bitmap representation"])
            }

            guard let graphicsContext = NSGraphicsContext(bitmapImageRep: bitmap) else {
                throw NSError(domain: "", code: 212, userInfo: [NSLocalizedDescriptionKey: "Could not create window bitmap graphics context"])
            }

            NSGraphicsContext.saveGraphicsState()
            defer { NSGraphicsContext.restoreGraphicsState() }
            NSGraphicsContext.current = graphicsContext
            graphicsContext.cgContext.interpolationQuality = .high
            graphicsContext.cgContext.draw(cgImage, in: CGRect(x: 0, y: 0, width: width, height: height))

            return try scaleBitmap(bitmap, scale: scale)
        }

        private func scaleBitmap(_ baseBitmap: NSBitmapImageRep, scale: CGFloat) throws -> NSBitmapImageRep {
            if abs(scale - 1.0) < 0.0001 {
                return baseBitmap
            }

            let targetWidth = max(Int(CGFloat(baseBitmap.pixelsWide) * scale), 1)
            let targetHeight = max(Int(CGFloat(baseBitmap.pixelsHigh) * scale), 1)
            guard let scaledBitmap = NSBitmapImageRep(
                bitmapDataPlanes: nil,
                pixelsWide: targetWidth,
                pixelsHigh: targetHeight,
                bitsPerSample: 8,
                samplesPerPixel: 4,
                hasAlpha: true,
                isPlanar: false,
                colorSpaceName: .deviceRGB,
                bytesPerRow: targetWidth * 4,
                bitsPerPixel: 32
            ) else {
                throw NSError(domain: "", code: 203, userInfo: [NSLocalizedDescriptionKey: "Could not allocate scaled bitmap"])
            }

            let image = NSImage(size: NSSize(width: CGFloat(baseBitmap.pixelsWide), height: CGFloat(baseBitmap.pixelsHigh)))
            image.addRepresentation(baseBitmap)

            NSGraphicsContext.saveGraphicsState()
            defer { NSGraphicsContext.restoreGraphicsState() }
            guard let graphicsContext = NSGraphicsContext(bitmapImageRep: scaledBitmap) else {
                throw NSError(domain: "", code: 204, userInfo: [NSLocalizedDescriptionKey: "Could not create bitmap graphics context"])
            }
            NSGraphicsContext.current = graphicsContext
            graphicsContext.cgContext.interpolationQuality = .high
            image.draw(
                in: NSRect(x: 0, y: 0, width: CGFloat(targetWidth), height: CGFloat(targetHeight)),
                from: NSRect(x: 0, y: 0, width: CGFloat(baseBitmap.pixelsWide), height: CGFloat(baseBitmap.pixelsHigh)),
                operation: .copy,
                fraction: 1.0
            )
            return scaledBitmap
        }

        private func rgbaData(from bitmap: NSBitmapImageRep) throws -> (Data, Int, Int) {
            guard let cgImage = bitmap.cgImage else {
                throw NSError(domain: "", code: 205, userInfo: [NSLocalizedDescriptionKey: "Could not create CGImage from bitmap"])
            }

            let width = cgImage.width
            let height = cgImage.height
            let bytesPerRow = width * 4
            let colorSpace = CGColorSpaceCreateDeviceRGB()
            let bitmapInfo = CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue

            var rgbaData = Data(count: height * bytesPerRow)
            let rendered = rgbaData.withUnsafeMutableBytes { bytes in
                guard let baseAddress = bytes.baseAddress else {
                    return false
                }
                guard let context = CGContext(
                    data: baseAddress,
                    width: width,
                    height: height,
                    bitsPerComponent: 8,
                    bytesPerRow: bytesPerRow,
                    space: colorSpace,
                    bitmapInfo: bitmapInfo
                ) else {
                    return false
                }
                context.draw(cgImage, in: CGRect(x: 0, y: 0, width: width, height: height))
                return true
            }

            if !rendered {
                throw NSError(domain: "", code: 206, userInfo: [NSLocalizedDescriptionKey: "Could not render RGBA pixel data"])
            }
            return (rgbaData, width, height)
        }

        private func writeBitmap(_ bitmap: NSBitmapImageRep, to url: URL, format: String, quality: Double?) throws {
            let fileType: NSBitmapImageRep.FileType = format == "jpeg" ? .jpeg : .png
            var properties: [NSBitmapImageRep.PropertyKey: Any] = [:]
            if let quality = quality, fileType == .jpeg {
                properties[.compressionFactor] = quality
            }
            guard let data = bitmap.representation(using: fileType, properties: properties) else {
                throw NSError(domain: "", code: 207, userInfo: [NSLocalizedDescriptionKey: "Could not encode screenshot data"])
            }
            try atomicWrite(data, to: url)
        }

        private func writePaxDevResponse<T: Encodable>(_ response: T, requestId: String, to responseDir: URL) throws {
            try FileManager.default.createDirectory(
                at: responseDir,
                withIntermediateDirectories: true,
                attributes: nil
            )
            let encoder = JSONEncoder()
            encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
            let data = try encoder.encode(response)
            try atomicWrite(data, to: responseDir.appendingPathComponent("\(requestId).json"))
        }

        private func writePaxDevErrorResponse(requestId: String, error: String, to responseDir: URL) throws {
            let response = [
                "request_id": requestId,
                "status": "error",
                "captures": [],
                "node_count": NSNull(),
                "tree_json": NSNull(),
                "error": error
            ] as [String : Any]
            let data = try JSONSerialization.data(withJSONObject: response, options: [.prettyPrinted, .sortedKeys])
            try FileManager.default.createDirectory(
                at: responseDir,
                withIntermediateDirectories: true,
                attributes: nil
            )
            try atomicWrite(data, to: responseDir.appendingPathComponent("\(requestId).json"))
        }

        private func atomicWrite(_ data: Data, to url: URL) throws {
            let tempURL = url.deletingPathExtension().appendingPathExtension("tmp")
            try data.write(to: tempURL, options: .atomic)
            if FileManager.default.fileExists(atPath: url.path) {
                try FileManager.default.removeItem(at: url)
            }
            try FileManager.default.moveItem(at: tempURL, to: url)
        }

        private func nowMs() -> UInt64 {
            UInt64(Date().timeIntervalSince1970 * 1000.0)
        }

        private func dispatchPointerInterrupt(_ type: String, event: NSEvent) {
            let point = convert(event.locationInWindow, from: nil)
            if type == "MouseDown" { pressedPoint = point }
            if type == "MouseUp" { pressedPoint = nil }
            dispatchPointerMouseInterrupt(type: type, x: point.x, y: point.y,
                                          modifiers: modifiers(event.modifierFlags),
                                          focusCanvas: false, dispatcher: nativeState.dispatcher)
        }

        override func cancelPointerInput() {
            guard let point = pressedPoint else { return }
            pressedPoint = nil
            dispatchPointerMouseInterrupt(type: "MouseCancel", x: point.x, y: point.y,
                                          focusCanvas: false, dispatcher: nativeState.dispatcher)
        }

        override func mouseDown(with event: NSEvent) {
            window?.makeFirstResponder(self)
            dispatchPointerInterrupt("MouseDown", event: event)
        }

        override func mouseDragged(with event: NSEvent) {
            dispatchPointerInterrupt("MouseMove", event: event)
        }

        override func mouseMoved(with event: NSEvent) {
            dispatchPointerInterrupt("MouseMove", event: event)
        }

        override func mouseUp(with event: NSEvent) {
            dispatchPointerInterrupt("MouseUp", event: event)
            dispatchPointerInterrupt("Click", event: event)
        }

        override func scrollWheel(with event: NSEvent) {
            if !PaxWheelInput.forward(event, from: self) {
                super.scrollWheel(with: event)
            }
        }

    }
}
