pragma Singleton
import QtQuick

// The interface's colours, in one place: a dark theme that matches the tool dock and the status pill
// (which float over the white page as dark glass). The page itself stays white, as it is the document.
QtObject {
    // Surfaces, from the back to the front.
    readonly property color window: "#1f2024"          // the options bar and the side panel
    readonly property color field: "#3b3e47"           // text boxes: lighter than the bar around them
    readonly property color surface: "#2a2c33"         // buttons, raised
    readonly property color surfaceHover: "#343740"
    readonly property color row: "#2a2c33"             // a panel row under the pointer
    readonly property color rowActive: "#2c3f66"       // the current layer
    readonly property color glass: "#e61c1d21"         // the dock and the pill
    // Lines.
    readonly property color divider: "#38ffffff"
    readonly property color border: "#4a4d57"
    readonly property color borderStrong: "#7a7e8a"     // a swatch or a check box outline, which must be seen
    readonly property color hover: "#30ffffff"
    // Text.
    readonly property color text: "#d4d7de"
    readonly property color textStrong: "#ffffff"
    readonly property color textDim: "#8c909c"
    readonly property color textOff: "#5d606a"         // a hidden layer's name
    // Colour.
    readonly property color accent: "#3d7bf7"
    readonly property color accentHover: "#5b92ff"
    readonly property color warning: "#ff8f66"
}
