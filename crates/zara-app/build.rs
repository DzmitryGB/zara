use cxx_qt_build::{CxxQtBuilder, QmlFile, QmlModule};

fn main() {
    // SAFETY: only adds an include path for our own headers.
    unsafe {
        CxxQtBuilder::new_qml_module(QmlModule::new("com.zara.app").qml_files([
            QmlFile::from("qml/main.qml"),
            QmlFile::from("qml/ColorPicker.qml"),
            QmlFile::from("qml/Section.qml"),
            QmlFile::from("qml/SidePanel.qml"),
            QmlFile::from("qml/Toolbar.qml"),
            QmlFile::from("qml/OptionsBar.qml"),
            QmlFile::from("qml/StatusPill.qml"),
            QmlFile::from("qml/Check.qml"),
            QmlFile::from("qml/Chip.qml"),
            QmlFile::from("qml/Theme.qml").singleton(true),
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
