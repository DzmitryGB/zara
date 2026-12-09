mod backend;

use cxx_qt_lib::{QGuiApplication, QQmlApplicationEngine, QUrl};

fn main() {
    backend::qobject::zara_register_types();
    let mut app = QGuiApplication::new();
    let mut engine = QQmlApplicationEngine::new();
    if let Some(engine) = engine.as_mut() {
        engine.load(&QUrl::from("qrc:/qt/qml/com/zara/app/qml/main.qml"));
    }
    if let Some(app) = app.as_mut() {
        app.exec();
    }
}
