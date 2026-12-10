#include "tilecanvas.h"

#include <QQuickWindow>
#include <QtMath>
#include <qqml.h>

namespace {
constexpr int kTile = 256;
constexpr int kMinZoom = -16;
constexpr int kMaxZoom = 16;

double levelScale(int zi) { return qPow(2.0, zi / 4.0); }

// A zoom key packs zoom index and DPR as zi * 1000 + dpr * 100 (DPR part < 500).
int zoomIndexOf(int key) { return qRound(key / 1000.0); }
int dprPartOf(int key) { return key - zoomIndexOf(key) * 1000; }

// Previous zoom levels kept (besides the current one) for the scaled preview.
constexpr int kFallbackLevels = 2;
}  // namespace

TileCanvas::TileCanvas(QQuickItem *parent) : QQuickItem(parent) {
    setFlag(ItemHasContents, true);
    setClip(true);
}

double TileCanvas::dpr() const {
    return window() ? window()->effectiveDevicePixelRatio() : 1.0;
}

int TileCanvas::zoomKey() const {
    return m_zoomIndex * 1000 + qMin(qRound(dpr() * 100.0), 499);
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
    touchKey(zoomKey());
    prune();
    emit viewChanged();
    update();
}

void TileCanvas::setView(double panX, double panY, int zoomIndex) {
    m_panX = panX;
    m_panY = panY;
    m_zoomIndex = qBound(kMinZoom, zoomIndex, kMaxZoom);
    touchKey(zoomKey());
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
    touchKey(zoom);
    notifyTilesChanged();
    update();
}

void TileCanvas::clearTiles() {
    m_tiles.clear();
    m_keyOrder.clear();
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

void TileCanvas::touchKey(int key) {
    m_keyOrder.removeOne(key);
    m_keyOrder.prepend(key);
}

// Keep the current level plus the most recent previous levels that actually have
// tiles (same DPR only); drop everything else and tiles far outside the viewport.
void TileCanvas::prune() {
    const int key = zoomKey();
    const double d = dpr();
    const int curZi = m_zoomIndex;

    QSet<int> keep{key};
    QSet<int> haveTiles;
    for (auto it = m_tiles.constBegin(); it != m_tiles.constEnd(); ++it) haveTiles.insert(it.key().zoom);
    int fallbacks = 0;
    for (int k : std::as_const(m_keyOrder)) {
        if (k == key || !haveTiles.contains(k) || dprPartOf(k) != dprPartOf(key)) continue;
        if (fallbacks++ < kFallbackLevels) keep.insert(k);
    }
    m_keyOrder.removeIf([&](int k) { return !keep.contains(k); });

    const double margin = 2.0 * kTile;
    const double vx0 = m_panX - margin, vx1 = m_panX + width() * d + margin;
    const double vy0 = m_panY - margin, vy1 = m_panY + height() * d + margin;
    for (auto it = m_tiles.begin(); it != m_tiles.end();) {
        const TileId &t = it.key();
        bool drop = !keep.contains(t.zoom);
        if (!drop) {
            // Tile extent in current-level device pixels.
            const double r = levelScale(curZi) / levelScale(zoomIndexOf(t.zoom));
            const double x0 = t.x * kTile * r, x1 = (t.x + 1) * kTile * r;
            const double y0 = t.y * kTile * r, y1 = (t.y + 1) * kTile * r;
            drop = x1 < vx0 || x0 > vx1 || y1 < vy0 || y0 > vy1;
        }
        if (drop)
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
        m_keyOrder.clear();
        touchKey(zoomKey());
        emit viewChanged();
        notifyTilesChanged();
        update();
    }
}

QSGNode *TileCanvas::updatePaintNode(QSGNode *old, UpdatePaintNodeData *) {
    if (!old) {
        m_root = new QSGNode;
        m_fallbackGroup = new QSGNode;  // appended first, so painted first (underneath)
        m_currentGroup = new QSGNode;
        m_root->appendChildNode(m_fallbackGroup);
        m_root->appendChildNode(m_currentGroup);
        m_nodes.clear();
    } else {
        m_root = old;
    }
    if (!window()) return m_root;

    // Remove nodes whose tile is gone.
    for (auto it = m_nodes.begin(); it != m_nodes.end();) {
        if (!m_tiles.contains(it.key())) {
            it.value()->parent()->removeChildNode(it.value());
            delete it.value();
            it = m_nodes.erase(it);
        } else {
            ++it;
        }
    }

    const int key = zoomKey();
    const double d = dpr();
    const double curScale = levelScale(m_zoomIndex);
    for (auto it = m_tiles.constBegin(); it != m_tiles.constEnd(); ++it) {
        const TileId &id = it.key();
        QSGSimpleTextureNode *node = m_nodes.value(id, nullptr);
        if (!node) {
            node = new QSGSimpleTextureNode;
            QSGTexture *tex = window()->createTextureFromImage(it.value(), QQuickWindow::TextureIsOpaque);
            node->setTexture(tex);
            node->setOwnsTexture(true);
            m_nodes.insert(id, node);
        }
        // Current-level tiles go on top; older levels are scaled and drawn smoothed beneath.
        const bool current = id.zoom == key;
        QSGNode *group = current ? m_currentGroup : m_fallbackGroup;
        if (node->parent() != group) {
            if (node->parent()) node->parent()->removeChildNode(node);
            group->appendChildNode(node);
        }
        node->setFiltering(current ? QSGTexture::Nearest : QSGTexture::Linear);

        // Snap edges to whole device pixels so neighbouring scaled tiles never leave seams.
        const double r = curScale / levelScale(zoomIndexOf(id.zoom));
        const double l = qFloor(id.x * kTile * r - m_panX);
        const double t = qFloor(id.y * kTile * r - m_panY);
        const double rt = qFloor((id.x + 1) * kTile * r - m_panX);
        const double b = qFloor((id.y + 1) * kTile * r - m_panY);
        node->setRect(QRectF(l / d, t / d, (rt - l) / d, (b - t) / d));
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
