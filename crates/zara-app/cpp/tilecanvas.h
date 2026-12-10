#pragma once

#include <QHash>
#include <QImage>
#include <QMatrix4x4>
#include <QObject>
#include <QQuickItem>
#include <QSGSimpleTextureNode>
#include <cstdint>

// Identifies a tile: zoom key (zoom index and DPR packed by the backend) plus tile coordinates.
struct TileId {
    int zoom;
    int x;
    int y;
    bool operator==(const TileId &o) const { return zoom == o.zoom && x == o.x && y == o.y; }
};

inline size_t qHash(const TileId &k, size_t seed = 0) noexcept {
    return qHashMulti(seed, k.zoom, k.x, k.y);
}

// A tile image with a version number: replacing an image bumps it, which tells the
// scene-graph node to swap in a new texture.
struct Tile {
    QImage img;
    quint64 ver = 0;
};

// Shows CPU-rendered tiles as scene-graph textures. While tiles for a new zoom level
// are still rendering, tiles from the most recent previous levels are drawn scaled
// underneath, so zooming shows a blurry image at once instead of blank space. Pan is in device pixels at the
// current zoom; the item converts to logical pixels with the window's DPR.
class TileCanvas : public QQuickItem {
    Q_OBJECT
    Q_PROPERTY(double panX READ panX NOTIFY viewChanged)
    Q_PROPERTY(double panY READ panY NOTIFY viewChanged)
    Q_PROPERTY(int zoomIndex READ zoomIndex NOTIFY viewChanged)
    Q_PROPERTY(double dpr READ dpr NOTIFY viewChanged)
    Q_PROPERTY(int tileCount READ tileCount NOTIFY tilesChanged)
    // Logical pixels per world unit at the current zoom.
    Q_PROPERTY(double scale READ scale NOTIFY viewChanged)
    Q_PROPERTY(bool overlayActive READ overlayActive NOTIFY overlayChanged)

public:
    explicit TileCanvas(QQuickItem *parent = nullptr);

    double panX() const { return m_panX; }
    double panY() const { return m_panY; }
    int zoomIndex() const { return m_zoomIndex; }
    double dpr() const;
    int tileCount() const { return m_tiles.size(); }
    double scale() const;
    bool overlayActive() const { return !m_overlayTiles.isEmpty(); }

    // Zoom key for the current view; must match what the backend renders tiles under.
    int zoomKey() const;

    Q_INVOKABLE void panBy(double dxLogical, double dyLogical);
    // Zoom by `step` levels (4 per octave) keeping the point (logical px) fixed.
    Q_INVOKABLE void zoomAt(int step, double xLogical, double yLogical);
    Q_INVOKABLE void setView(double panX, double panY, int zoomIndex);
    // Zoom so the world rectangle fills the item (less `marginPx` logical pixels on each
    // side), centred. Picks the largest zoom step that still fits, so the result can
    // leave a little slack. A flat rectangle (zero width or height) fits by its other side.
    Q_INVOKABLE void zoomToRect(double x0, double y0, double x1, double y1, double marginPx);
    // Screen (logical px, item coordinates) <-> world.
    Q_INVOKABLE double worldX(double xLogical) const;
    Q_INVOKABLE double worldY(double yLogical) const;

    // The overlay is a transparent layer (the objects being dragged) drawn above the
    // tiles and shifted by an offset, so dragging never re-renders anything.
    Q_INVOKABLE void setOverlayOffset(double dxLogical, double dyLogical);
    // Place the overlay with a general 2D affine in logical item pixels:
    // x' = a*x + c*y + tx, y' = b*x + d*y + ty. Used for scale and rotate previews,
    // where the already-rendered tiles are resampled until the sharp result arrives.
    Q_INVOKABLE void setOverlayTransform(double a, double b, double c, double d, double tx, double ty);
    Q_INVOKABLE void clearOverlay();
    void setOverlayTile(int x, int y, const uint8_t *rgba, uint8_t *owner);

    // Takes shared ownership of the pixels: `owner` is released via zara_release_tile
    // when the last QImage using them is destroyed (no copy).
    void setTile(int zoom, int x, int y, const uint8_t *rgba, uint8_t *owner);
    void clearTiles();

signals:
    void viewChanged();
    void tilesChanged();
    void overlayChanged();

protected:
    QSGNode *updatePaintNode(QSGNode *old, UpdatePaintNodeData *) override;
    void geometryChange(const QRectF &n, const QRectF &o) override;
    void itemChange(ItemChange change, const ItemChangeData &data) override;

private:
    void prune();
    void touchKey(int key);  // mark a zoom key as most recently used
    void notifyTilesChanged();  // coalesced: at most one signal per event-loop turn

    double m_panX = 0;
    double m_panY = 0;
    int m_zoomIndex = 0;
    QHash<TileId, Tile> m_tiles;
    QHash<TileId, QSGSimpleTextureNode *> m_nodes;
    QHash<TileId, quint64> m_nodeVer;  // version of the texture each node currently shows
    quint64 m_verCounter = 0;
    QSGNode *m_root = nullptr;
    QSGNode *m_fallbackGroup = nullptr;  // previous zoom levels, drawn scaled, underneath
    QSGNode *m_currentGroup = nullptr;   // tiles of the current zoom level
    QHash<QPoint, Tile> m_overlayTiles;
    QHash<QPoint, QSGSimpleTextureNode *> m_overlayNodes;
    QHash<QPoint, quint64> m_overlayNodeVer;
    QSGTransformNode *m_overlayGroup = nullptr;
    QPointF m_overlayOffset;  // device pixels, pure translation only
    QMatrix4x4 m_overlayMatrix;  // logical item pixels, used when the transform is not a pure translation
    bool m_overlayPure = true;
    QList<int> m_keyOrder;               // zoom keys, most recently used first
    bool m_notifyPending = false;
};

extern "C" void zara_release_tile(void *owner);

// Called once from main() before the QML engine loads.
void zara_register_types();
// Overlay tile for the layer that follows the mouse while dragging (same ownership rules).
void zara_canvas_set_overlay_tile(QObject *canvas, int x, int y, const uint8_t *rgba, uint8_t *owner);
void zara_canvas_clear_overlay(QObject *canvas);
// Rust -> canvas hand-off of one finished tile (256x256 RGBA, premultiplied), zero-copy.
// `owner` is an Arc<TileBuf> reference that Rust releases through zara_release_tile.
void zara_canvas_set_tile(QObject *canvas, int zoom, int x, int y, const uint8_t *rgba, uint8_t *owner);
// Zoom key of the canvas's current view.
int zara_canvas_zoom_key(QObject *canvas);
// Forget every tile (the scene changed).
void zara_canvas_clear(QObject *canvas);
