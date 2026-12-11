#pragma once

#include <QObject>
#include <QString>

// The system clipboard, for QML. Zara puts several formats on it at once so that other
// programs can take their pick: its own objects (to paste back with full fidelity), SVG
// (vector, for Inkscape and browsers), plain text (the same SVG) and a PNG (for programs
// that only know bitmaps).
class Clipboard : public QObject {
    Q_OBJECT
public:
    explicit Clipboard(QObject *parent = nullptr);

    // An empty string leaves that format out.
    Q_INVOKABLE void set(const QString &zara, const QString &svg, const QString &pngBase64);
    // The data of a format as UTF-8 text, or "" if the clipboard has no such format.
    Q_INVOKABLE QString text(const QString &mime) const;
    Q_INVOKABLE QString plainText() const;
    Q_INVOKABLE void setPlainText(const QString &text);
    Q_INVOKABLE bool hasImage() const;
    // The formats on offer, one per line (for diagnostics).
    Q_INVOKABLE QString formats() const;
};
