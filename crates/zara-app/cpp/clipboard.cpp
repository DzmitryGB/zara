#include "clipboard.h"

#include <QByteArray>
#include <QClipboard>
#include <QGuiApplication>
#include <QMimeData>

namespace {
// Anything bigger did not come from a sensible program; refuse to copy it into a QString.
constexpr qsizetype kMaxText = 256 * 1024 * 1024;
const char *const kZaraMime = "application/x-zara-clip";
}

Clipboard::Clipboard(QObject *parent) : QObject(parent) {}

void Clipboard::set(const QString &zara, const QString &svg, const QString &pngBase64) {
    auto *data = new QMimeData;
    if (!zara.isEmpty()) data->setData(kZaraMime, zara.toUtf8());
    if (!svg.isEmpty()) {
        data->setData(QStringLiteral("image/svg+xml"), svg.toUtf8());
        data->setText(svg);
    }
    if (!pngBase64.isEmpty())
        data->setData(QStringLiteral("image/png"), QByteArray::fromBase64(pngBase64.toLatin1()));
    // The clipboard takes ownership.
    QGuiApplication::clipboard()->setMimeData(data);
}

QString Clipboard::text(const QString &mime) const {
    const QMimeData *d = QGuiApplication::clipboard()->mimeData();
    if (!d || !d->hasFormat(mime)) return QString();
    const QByteArray bytes = d->data(mime);
    if (bytes.size() > kMaxText) return QString();
    return QString::fromUtf8(bytes);
}

void Clipboard::setPlainText(const QString &text) {
    QGuiApplication::clipboard()->setText(text);
}

QString Clipboard::plainText() const {
    const QMimeData *d = QGuiApplication::clipboard()->mimeData();
    if (!d || !d->hasText()) return QString();
    const QString t = d->text();
    return t.size() > kMaxText ? QString() : t;
}

bool Clipboard::hasImage() const {
    const QMimeData *d = QGuiApplication::clipboard()->mimeData();
    return d && d->hasImage();
}

QString Clipboard::formats() const {
    const QMimeData *d = QGuiApplication::clipboard()->mimeData();
    return d ? d->formats().join(QLatin1Char('\n')) : QString();
}
