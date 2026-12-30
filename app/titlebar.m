// Holds a window still while the pointer is on a control in its title bar. `ui` draws under the whole
// bar in one view, which macOS takes for empty title bar all over, and passes each press on to the bar
// behind it: a press on a button there also dragged the window, which kept the button under the
// pointer, so letting go clicked it. macOS decides on a drag before the app hears of the press, so the
// window has to be still by then; a view of its own over each control is not enough (macOS 27).
#import <AppKit/AppKit.h>
#include <stdint.h>

void *blood_mac_nswindow(uint64_t host); // pkg/ui/mac/ui_abi.h

// `rects` is x, y, width and height of each control, in points from the window's top left.
void clanka_titlebar_controls(uint64_t host, const float *rects, size_t len) {
    @autoreleasepool {
        NSWindow *win = (__bridge NSWindow *)blood_mac_nswindow(host);
        // A press keeps what it began with, wherever the pointer goes.
        if (!win || NSEvent.pressedMouseButtons != 0) return;
        NSPoint at = win.mouseLocationOutsideOfEventStream;
        BOOL still = NO;
        if (at.y >= NSMaxY(win.contentLayoutRect)) {
            at.y = NSHeight(win.contentView.frame) - at.y;
            for (size_t i = 0; i + 3 < len && !still; i += 4)
                still = NSPointInRect(at, NSMakeRect(rects[i], rects[i + 1], rects[i + 2], rects[i + 3]));
        }
        if (win.movable == still) win.movable = !still;
    }
}
