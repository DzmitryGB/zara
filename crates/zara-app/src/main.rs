mod backend;

use cxx_qt_lib::{QGuiApplication, QQmlApplicationEngine, QString, QUrl};

fn main() {
    backend::qobject::zara_register_types();
    let mut app = QGuiApplication::new();
    // Settings (toolbar placement and the like) are stored under this name.
    if let Some(mut app) = app.as_mut() {
        app.as_mut().set_organization_name(&QString::from("Zara"));
        app.as_mut().set_application_name(&QString::from("Zara"));
    }
    let mut engine = QQmlApplicationEngine::new();
    if let Some(engine) = engine.as_mut() {
        engine.load(&QUrl::from("qrc:/qt/qml/com/zara/app/qml/main.qml"));
    }
    if let Some(app) = app.as_mut() {
        app.exec();
    }
}
