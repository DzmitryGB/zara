#include "tilecanvas.h"
#include "clipboard.h"

#include <QQuickWindow>
#include <cmath>
#include <limits>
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

double TileCanvas::scale() const { return levelScale(m_zoomIndex); }

double TileCanvas::worldX(double x) const { return (m_panX / dpr() + x) / scale(); }
double TileCanvas::worldY(double y) const { return (m_panY / dpr() + y) / scale(); }

void TileCanvas::setOverlayOffset(double dx, double dy) {
    setOverlayTransform(1, 0, 0, 1, dx, dy);
}

void TileCanvas::setOverlayTransform(double a, double b, double c, double d, double tx, double ty) {
    m_overlayPure = qFuzzyCompare(a, 1.0) && qFuzzyCompare(d, 1.0) && qFuzzyIsNull(b) && qFuzzyIsNull(c);
    if (m_overlayPure) {
        m_overlayOffset = QPointF(tx * dpr(), ty * dpr());
        m_overlayMatrix = QMatrix4x4();
    } else {
        m_overlayOffset = QPointF();
        m_overlayMatrix = QMatrix4x4(a, c, 0, tx,
                                     b, d, 0, ty,
                                     0, 0, 1, 0,
                                     0, 0, 0, 1);
    }
    update();
}

void TileCanvas::clearOverlay() {
    const bool had = !m_overlayTiles.isEmpty();
    m_overlayTiles.clear();
    m_overlayOffset = QPointF();
    m_overlayMatrix = QMatrix4x4();
    m_overlayPure = true;
    update();
    if (had) emit overlayChanged();
}

void TileCanvas::setOverlayTile(int x, int y, const uint8_t *rgba, uint8_t *owner) {
    QImage img(rgba, kTile, kTile, kTile * 4, QImage::Format_RGBA8888_Premultiplied, zara_release_tile, owner);
    const bool first = m_overlayTiles.isEmpty();
    m_overlayTiles.insert(QPoint(x, y), Tile{img, ++m_verCounter});
    update();
    if (first) emit overlayChanged();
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

void TileCanvas::zoomToRect(double x0, double y0, double x1, double y1, double marginPx) {
    const double availW = width() - 2 * marginPx;
    const double availH = height() - 2 * marginPx;
    const double ww = x1 - x0;
    const double wh = y1 - y0;
    if (availW <= 0 || availH <= 0 || (ww <= 0 && wh <= 0)) return;
    // Pixels per world unit that fits the rectangle on both axes.
    double fit = std::numeric_limits<double>::max();
    if (ww > 0) fit = qMin(fit, availW / ww);
    if (wh > 0) fit = qMin(fit, availH / wh);
    // Largest step with levelScale(zi) <= fit (4 steps per octave).
    const int zi = qBound(kMinZoom, int(qFloor(4.0 * std::log2(fit))), kMaxZoom);
    const double s = levelScale(zi);
    const double d = dpr();
    const double cx = (x0 + x1) / 2;
    const double cy = (y0 + y1) / 2;
    // Pan is in device pixels: the world centre lands on the item centre.
    setView((cx * s - width() / 2) * d, (cy * s - height() / 2) * d, zi);
}

void TileCanvas::setTile(int zoom, int x, int y, const uint8_t *rgba, uint8_t *owner) {
    if (zoom != zoomKey()) {  // stale: rendered for a view we've left
        zara_release_tile(owner);
        return;
    }
    QImage img(rgba, kTile, kTile, kTile * 4, QImage::Format_RGBA8888_Premultiplied, zara_release_tile, owner);
    m_tiles.insert({zoom, x, y}, Tile{img, ++m_verCounter});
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
        m_overlayTiles.clear();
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
        m_overlayGroup = new QSGTransformNode;  // topmost
        m_root->appendChildNode(m_fallbackGroup);
        m_root->appendChildNode(m_currentGroup);
        m_root->appendChildNode(m_overlayGroup);
        m_nodes.clear();
        m_nodeVer.clear();
        m_overlayNodes.clear();
        m_overlayNodeVer.clear();
    } else {
        m_root = old;
    }
    if (!window()) return m_root;

    // Remove nodes whose tile is gone.
    for (auto it = m_nodes.begin(); it != m_nodes.end();) {
        if (!m_tiles.contains(it.key())) {
            it.value()->parent()->removeChildNode(it.value());
            delete it.value();
            m_nodeVer.remove(it.key());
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
        if (!node || m_nodeVer.value(id) != it.value().ver) {
            QSGTexture *tex = window()->createTextureFromImage(it.value().img, QQuickWindow::TextureIsOpaque);
            if (!node) {
                node = new QSGSimpleTextureNode;
                node->setOwnsTexture(true);
                m_nodes.insert(id, node);
            } else {
                // A re-rendered tile replaced the image: swap the texture, free the old one.
                QSGTexture *old = node->texture();
                node->setOwnsTexture(false);
                node->setTexture(tex);
                delete old;
                node->setOwnsTexture(true);
            }
            if (node->texture() != tex) node->setTexture(tex);
            m_nodeVer.insert(id, it.value().ver);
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

    // Overlay: the layer being dragged, shifted by the current offset (whole device pixels).
    for (auto it = m_overlayNodes.begin(); it != m_overlayNodes.end();) {
        if (!m_overlayTiles.contains(it.key())) {
            m_overlayGroup->removeChildNode(it.value());
            delete it.value();
            m_overlayNodeVer.remove(it.key());
            it = m_overlayNodes.erase(it);
        } else {
            ++it;
        }
    }
    // A pure translation snaps to whole device pixels (crisp); anything else is applied as
    // a scene-graph matrix and the tiles are resampled with linear filtering.
    const double ox = qRound(m_overlayOffset.x());
    const double oy = qRound(m_overlayOffset.y());
    m_overlayGroup->setMatrix(m_overlayMatrix);
    for (auto it = m_overlayTiles.constBegin(); it != m_overlayTiles.constEnd(); ++it) {
        QSGSimpleTextureNode *node = m_overlayNodes.value(it.key(), nullptr);
        if (!node || m_overlayNodeVer.value(it.key()) != it.value().ver) {
            QSGTexture *tex = window()->createTextureFromImage(it.value().img);  // keeps its alpha
            if (!node) {
                node = new QSGSimpleTextureNode;
                node->setOwnsTexture(true);
                node->setFiltering(QSGTexture::Nearest);
                node->setTexture(tex);  // before appending: the renderer reads it right away
                m_overlayGroup->appendChildNode(node);
                m_overlayNodes.insert(it.key(), node);
            } else {
                QSGTexture *old = node->texture();
                node->setOwnsTexture(false);
                node->setTexture(tex);
                delete old;
                node->setOwnsTexture(true);
            }
            if (node->texture() != tex) node->setTexture(tex);
            m_overlayNodeVer.insert(it.key(), it.value().ver);
        }
        const double l = it.key().x() * kTile - m_panX + ox;
        const double t = it.key().y() * kTile - m_panY + oy;
        node->setFiltering(m_overlayPure ? QSGTexture::Nearest : QSGTexture::Linear);
        node->setRect(QRectF(l / d, t / d, kTile / d, kTile / d));
    }
    return m_root;
}

void zara_register_types() {
    qmlRegisterType<TileCanvas>("com.zara.app", 1, 0, "TileCanvas");
    qmlRegisterType<Clipboard>("com.zara.app", 1, 0, "Clipboard");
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

void zara_canvas_set_overlay_tile(QObject *canvas, int x, int y, const uint8_t *rgba, uint8_t *owner) {
    if (auto *c = qobject_cast<TileCanvas *>(canvas))
        c->setOverlayTile(x, y, rgba, owner);
    else
        zara_release_tile(owner);
}

void zara_canvas_clear_overlay(QObject *canvas) {
    if (auto *c = qobject_cast<TileCanvas *>(canvas)) c->clearOverlay();
}

void zara_canvas_clear(QObject *canvas) {
    if (auto *c = qobject_cast<TileCanvas *>(canvas)) c->clearTiles();
}
