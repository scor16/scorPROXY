//! Capture d'une fenêtre par son identifiant ou par un motif de nom, avec ScreenCaptureKit :
//! fonctionne quelle que soit la position de la fenêtre (devant, derrière, ailleurs), sans
//! clic ni mise au premier plan.
//!
//! Usage : shoot [--id <CGWindowID>] [<motif>] [<sortie.png>]
//!
//! L'autorisation « Enregistrement d'écran » peut être demandée une fois au premier appel ;
//! après un refus, accorder l'autorisation dans Réglages Système → Confidentialité et
//! sécurité → Enregistrement d'écran.

import AppKit
import CoreGraphics
import Foundation
import ScreenCaptureKit

/// Parcourt les arguments : `--id <n>` ou un motif de nom, puis le fichier de sortie.
func arguments() -> (id: CGWindowID?, pattern: String?, output: String) {
    var args = Array(CommandLine.arguments.dropFirst())
    var id: CGWindowID?
    if let index = args.firstIndex(of: "--id") {
        guard index + 1 < args.count, let parsed = CGWindowID(args[index + 1]) else {
            print("usage : shoot [--id <id>] [<motif>] [<sortie.png>]")
            exit(2)
        }
        id = parsed
        args.removeSubrange(index...index + 1)
    }
    let output = args.last { !$0.hasPrefix("--") && $0.lowercased().hasSuffix(".png") } ?? "/tmp/scorproxy-window.png"
    let pattern = args.first { !$0.hasPrefix("--") && $0 != output }
    return (id, pattern, output)
}

let (wantedID, pattern, output) = arguments()
let application = NSApplication.shared
application.setActivationPolicy(.accessory)

Task { @MainActor in
    do {
        // `onScreenWindowsOnly: false` : la fenêtre peut être sur un autre espace.
        let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: false)
        let needle = pattern?.lowercased()
        let candidates = content.windows.filter { window in
            guard window.windowLayer == 0, window.frame.width >= 200, window.frame.height >= 150 else { return false }
            if let wantedID { return window.windowID == wantedID }
            guard let needle else { return true }
            let owner = (window.owningApplication?.applicationName ?? "").lowercased()
            let title = (window.title ?? "").lowercased()
            return owner.contains(needle) || title.contains(needle)
        }
        guard let target = candidates.max(by: { $0.frame.width * $0.frame.height < $1.frame.width * $1.frame.height }) else {
            print("aucune fenêtre")
            exit(1)
        }
        let filter = SCContentFilter(desktopIndependentWindow: target)
        let scale = NSScreen.screens.first?.backingScaleFactor ?? 2
        let configuration = SCStreamConfiguration()
        configuration.width = Int(target.frame.width * scale)
        configuration.height = Int(target.frame.height * scale)
        configuration.showsCursor = false
        configuration.ignoreShadowsSingleWindow = true
        let image = try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: configuration)
        let data = NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])!
        try data.write(to: URL(fileURLWithPath: output))
        print("\(output) \(image.width)×\(image.height) fenêtre \(target.windowID) « \(target.title ?? target.owningApplication?.applicationName ?? "?") »")
        exit(0)
    } catch {
        print("capture refusée : \(error.localizedDescription)")
        exit(1)
    }
}

application.run()
