//! Liste les fenêtres présentes (toutes, même recouvertes) : identifiant, application, titre,
//! position et taille. Sert à retrouver une fenêtre avant capture ou pilotage.
//!
//! Usage : swift tools/windows.swift [motif] [--all]

import CoreGraphics
import Foundation

let arguments = CommandLine.arguments.dropFirst()
let pattern = arguments.first(where: { !$0.hasPrefix("--") })?.lowercased()
let all = arguments.contains("--all")

let windows = (CGWindowListCopyWindowInfo([.optionAll], kCGNullWindowID) as? [[String: Any]]) ?? []
for window in windows {
    let owner = (window[kCGWindowOwnerName as String] as? String) ?? ""
    let title = (window[kCGWindowName as String] as? String) ?? ""
    guard let id = window[kCGWindowNumber as String] as? UInt32 else { continue }
    let layer = (window[kCGWindowLayer as String] as? Int) ?? 0
    if layer != 0 && !all { continue }
    if let pattern, !owner.lowercased().contains(pattern), !title.lowercased().contains(pattern) { continue }
    let bounds = (window[kCGWindowBounds as String] as? [String: Any]) ?? [:]
    let x = (bounds["X"] as? Double) ?? 0
    let y = (bounds["Y"] as? Double) ?? 0
    let width = (bounds["Width"] as? Double) ?? 0
    let height = (bounds["Height"] as? Double) ?? 0
    print("\(id)\t\(owner)\t\(Int(width))x\(Int(height))\t\(Int(x)),\(Int(y))\t\(title)")
}
