#include "tilecanvas.h"

#include <QQuickWindow>
#include <QtMath>
#include <qqml.h>

namespace {
constexpr int kTile = 256;
constexpr int kMinZoom = -16;
constexpr int kMaxZoom = 16;

double levelScale(int zi) { return qPow(2.0, zi / 4.0); }
}  // namespace

TileCanvas::TileCanvas(QQuickItem *parent) : QQuickItem(parent) {
    setFlag(ItemHasContents, true);
    setClip(true);
}

double TileCanvas::dpr() const {
    return window() ? window()->effectiveDevicePixelRatio() : 1.0;
}

int TileCanvas::zoomKey() const {
    return m_zoomIndex * 1000 + qRound(dpr() * 100.0);
}

void TileCanvas::panBy(double dx, double dy) {
    m_panX -= dx * dpr();
    m_panY -= dy * dpr();
    emit viewChanged();
    update();
}

void TileCanvas::zoomAt(int step, double x, double y) {
    const int zi = qBound(kMinZoom, m_zoomIndex + step, kMaxZoom);
    if (zi == m_zoomIndex) return;
    const double d = dpr();
    const double ratio = levelScale(zi) / levelScale(m_zoomIndex);
    // Keep the world point under the cursor fixed.
    m_panX = (m_panX + x * d) * ratio - x * d;
    m_panY = (m_panY + y * d) * ratio - y * d;
    m_zoomIndex = zi;
    prune();
    emit viewChanged();
    update();
}

void TileCanvas::setView(double panX, double panY, int zoomIndex) {
    m_panX = panX;
    m_panY = panY;
    m_zoomIndex = qBound(kMinZoom, zoomIndex, kMaxZoom);
    prune();
    emit viewChanged();
    update();
}

void TileCanvas::setTile(int zoom, int x, int y, const uint8_t *rgba, uint8_t *owner) {
    if (zoom != zoomKey()) {  // stale: rendered for a view we've left
        zara_release_tile(owner);
        return;
    }
    QImage img(rgba, kTile, kTile, kTile * 4, QImage::Format_RGBA8888_Premultiplied, zara_release_tile, owner);
    m_tiles.insert({zoom, x, y}, img);
    notifyTilesChanged();
    update();
}

void TileCanvas::clearTiles() {
    m_tiles.clear();
    notifyTilesChanged();
    update();
}

void TileCanvas::notifyTilesChanged() {
    if (m_notifyPending) return;
    m_notifyPending = true;
    QMetaObject::invokeMethod(
        this,
        [this] {
            m_notifyPending = false;
            emit tilesChanged();
        },
        Qt::QueuedConnection);
}

// Drop tiles that belong to another zoom/DPR or lie far outside the viewport.
void TileCanvas::prune() {
    const int key = zoomKey();
    const double d = dpr();
    const int x0 = qFloor(m_panX / kTile) - 2;
    const int x1 = qFloor((m_panX + width() * d) / kTile) + 2;
    const int y0 = qFloor(m_panY / kTile) - 2;
    const int y1 = qFloor((m_panY + height() * d) / kTile) + 2;
    for (auto it = m_tiles.begin(); it != m_tiles.end();) {
        const TileId &t = it.key();
        if (t.zoom != key || t.x < x0 || t.x > x1 || t.y < y0 || t.y > y1)
            it = m_tiles.erase(it);
        else
            ++it;
    }
}

void TileCanvas::geometryChange(const QRectF &n, const QRectF &o) {
    QQuickItem::geometryChange(n, o);
    emit viewChanged();  // visible tile range changed
    update();
}

void TileCanvas::itemChange(ItemChange change, const ItemChangeData &data) {
    QQuickItem::itemChange(change, data);
    if (change == ItemDevicePixelRatioHasChanged || change == ItemSceneChange) {
        m_tiles.clear();
        emit viewChanged();
        notifyTilesChanged();
        update();
    }
}

QSGNode *TileCanvas::updatePaintNode(QSGNode *old, UpdatePaintNodeData *) {
    if (!old) {
        m_root = new QSGNode;
        m_nodes.clear();
    } else {
        m_root = old;
    }
    if (!window()) return m_root;

    // Remove nodes whose tile is gone.
    for (auto it = m_nodes.begin(); it != m_nodes.end();) {
        if (!m_tiles.contains(it.key())) {
            m_root->removeChildNode(it.value());
            delete it.value();
            it = m_nodes.erase(it);
        } else {
            ++it;
        }
    }

    const double d = dpr();
    const double sizeLogical = kTile / d;
    for (auto it = m_tiles.constBegin(); it != m_tiles.constEnd(); ++it) {
        const TileId &id = it.key();
        QSGSimpleTextureNode *node = m_nodes.value(id, nullptr);
        if (!node) {
            node = new QSGSimpleTextureNode;
            QSGTexture *tex = window()->createTextureFromImage(it.value(), QQuickWindow::TextureIsOpaque);
            node->setTexture(tex);
            node->setOwnsTexture(true);
            node->setFiltering(QSGTexture::Nearest);
            m_root->appendChildNode(node);
            m_nodes.insert(id, node);
        }
        node->setRect(QRectF((id.x * kTile - m_panX) / d, (id.y * kTile - m_panY) / d, sizeLogical, sizeLogical));
    }
    return m_root;
}

void zara_register_types() {
    qmlRegisterType<TileCanvas>("com.zara.app", 1, 0, "TileCanvas");
}

void zara_canvas_set_tile(QObject *canvas, int zoom, int x, int y, const uint8_t *rgba, uint8_t *owner) {
    if (auto *c = qobject_cast<TileCanvas *>(canvas))
        c->setTile(zoom, x, y, rgba, owner);
    else
        zara_release_tile(owner);
}

int zara_canvas_zoom_key(QObject *canvas) {
    auto *c = qobject_cast<TileCanvas *>(canvas);
    return c ? c->zoomKey() : 0;
}

void zara_canvas_clear(QObject *canvas) {
    if (auto *c = qobject_cast<TileCanvas *>(canvas)) c->clearTiles();
}
