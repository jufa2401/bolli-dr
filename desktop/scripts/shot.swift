// Screenshots and mouse input for the running desktop app, for checking the screens on the Mac mini (no window is
// opened on the build host). Needs the Screen Recording and Accessibility permissions of the terminal running it.
//
//   swiftc -O desktop/scripts/shot.swift -o /tmp/shot
//   SHOT_PID=1234 /tmp/shot ...  # only the window of that process (when several bolli-desktop run)
//   /tmp/shot window            # prints "id x y w h" of bolli-desktop's window
//   /tmp/shot capture OUT.png   # the window, as a PNG
//   /tmp/shot click X Y [right|long]   # a click at X,Y inside the window (logical px from its top left);
//                                      # right: the right button, long: the left button held 0.8 s
import AppKit
import CoreGraphics
import Foundation

let wantedPid = ProcessInfo.processInfo.environment["SHOT_PID"].flatMap { Int($0) }

func windowInfo() -> (id: CGWindowID, rect: CGRect)? {
    guard let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] else { return nil }
    for w in list {
        guard let owner = w[kCGWindowOwnerName as String] as? String, owner == "bolli-desktop" || owner == "Bolli DR" else { continue }
        if let pid = wantedPid, (w[kCGWindowOwnerPID as String] as? Int) != pid { continue }
        guard let b = w[kCGWindowBounds as String] as? [String: CGFloat], let id = w[kCGWindowNumber as String] as? Int else { continue }
        let rect = CGRect(x: b["X"] ?? 0, y: b["Y"] ?? 0, width: b["Width"] ?? 0, height: b["Height"] ?? 0)
        if rect.width > 300 { return (CGWindowID(id), rect) }
    }
    return nil
}

func post(_ type: CGEventType, _ at: CGPoint, _ button: CGMouseButton) {
    CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: at, mouseButton: button)?.post(tap: .cghidEventTap)
}

let args = CommandLine.arguments
guard args.count >= 2, let win = windowInfo() else {
    print("usage: shot window | capture OUT.png | click X Y [right|long]   (is bolli-desktop running?)")
    exit(2)
}
switch args[1] {
case "window":
    print(win.id, Int(win.rect.minX), Int(win.rect.minY), Int(win.rect.width), Int(win.rect.height))
case "capture" where args.count >= 3:
    let p = Process()
    p.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    p.arguments = ["-x", "-o", "-l", String(win.id), args[2]]
    try p.run()
    p.waitUntilExit()
case "click" where args.count >= 4:
    let at = CGPoint(x: win.rect.minX + (Double(args[2]) ?? 0), y: win.rect.minY + (Double(args[3]) ?? 0))
    let mode = args.count > 4 ? args[4] : "left"
    post(.mouseMoved, at, .left)
    usleep(300_000)
    switch mode {
    case "right":
        post(.rightMouseDown, at, .right)
        usleep(80_000)
        post(.rightMouseUp, at, .right)
    case "long":
        post(.leftMouseDown, at, .left)
        usleep(800_000)
        post(.leftMouseUp, at, .left)
    default:
        post(.leftMouseDown, at, .left)
        usleep(60_000)
        post(.leftMouseUp, at, .left)
    }
default:
    print("unknown command")
    exit(2)
}
