use cxx_qt_build::{CxxQtBuilder, QmlModule};

fn main() {
    // SAFETY: only adds an include path for our own headers.
    unsafe {
        CxxQtBuilder::new_qml_module(QmlModule::new("com.zara.app").qml_files([
            "qml/main.qml",
            "qml/ColorPicker.qml",
            "qml/Section.qml",
            "qml/SidePanel.qml",
            "qml/Toolbar.qml",
            "qml/OptionsBar.qml",
            "qml/StatusPill.qml",
        ]))
        .qt_module("Quick")
        .qt_module("Qml")
        .file("src/backend.rs")
        .cpp_files([
            "cpp/tilecanvas.h",
            "cpp/tilecanvas.cpp",
            "cpp/clipboard.h",
            "cpp/clipboard.cpp",
        ])
        .cc_builder(|cc| {
            cc.include("cpp");
        })
        .build();
    }
}
