#pragma once

#include "app_state.h"
#include "imgui.h"
#include <cstdint>
#include <vector>

struct World3DVoxelHit {
    bool hit = false;
    int dx = 0;
    int dy = 0;
    int dz = 0;
    uint8_t matId = 0;
    float t = 1e9f;
};

struct World3DCamera {
    float yawDeg = 45.0f;      // 45° = classic Factorio isometric corner
    float pitchDeg = 48.0f;    // 48° = isometric; 88.5° = straight top-down
    float zoom = 26.0f;        // half-height in world blocks (smaller = zoomed in)
    float panX = 0.0f;         // world offset relative to bot origin
    float panY = 0.0f;
    float panZ = 0.0f;
    bool followBot = true;
    bool showBadges = true;
    bool showGrid = false;
};

class WorldRenderer3D {
public:
    WorldRenderer3D() = default;
    ~WorldRenderer3D();

    bool init();
    void shutdown();

    // Render 3D voxel scene into offscreen OpenGL FBO and return texture ID for ImGui::Image
    uint32_t render(
        const World3DSnapshot& snap,
        const World3DCamera& cam,
        int width,
        int height,
        const World3DVoxelHit* hoverHit,
        bool hasSelection,
        int selMinX, int selMinY, int selMinZ,
        int selMaxX, int selMaxY, int selMaxZ,
        float accentR, float accentG, float accentB
    );

    // Project a point (relative to snap origin) onto screen coordinates inside canvas [p0..p0+sz]
    bool projectToScreen(
        const World3DCamera& cam,
        const World3DSnapshot& snap,
        float wx, float wy, float wz,
        ImVec2 canvasPos, ImVec2 canvasSize,
        ImVec2& outScreen
    ) const;

    // Cast a ray from canvas mouse position to find the exact 3D voxel under the cursor
    World3DVoxelHit raycast(
        const World3DCamera& cam,
        const World3DSnapshot& snap,
        ImVec2 mousePos,
        ImVec2 canvasPos, ImVec2 canvasSize
    ) const;

    // Intersect mouse ray with horizontal plane y = planeY (for Factorio ground box selection & panning)
    bool raycastGroundPlane(
        const World3DCamera& cam,
        const World3DSnapshot& snap,
        ImVec2 mousePos,
        ImVec2 canvasPos, ImVec2 canvasSize,
        float planeY,
        float& outX, float& outZ
    ) const;

    static const char* materialName(uint8_t matId);

private:
    bool initialized_ = false;
    bool gl_ok_ = false;

    uint32_t fbo_ = 0;
    uint32_t color_tex_ = 0;
    uint32_t depth_rbo_ = 0;
    int fbo_w_ = 0;
    int fbo_h_ = 0;

    uint32_t atlas_tex_ = 0;
    uint32_t block_prog_ = 0;
    uint32_t color_prog_ = 0;

    uint32_t opaque_vao_ = 0;
    uint32_t opaque_vbo_ = 0;
    int opaque_verts_ = 0;

    uint32_t trans_vao_ = 0;
    uint32_t trans_vbo_ = 0;
    int trans_verts_ = 0;

    uint32_t dyn_vao_ = 0;
    uint32_t dyn_vbo_ = 0;

    uint32_t line_vao_ = 0;
    uint32_t line_vbo_ = 0;

    uint64_t cached_version_ = 0;

    bool ensureFbo(int w, int h);
    void buildProceduralAtlas();
    void rebuildWorldMesh(const World3DSnapshot& snap);
    void computeMatrices(
        const World3DCamera& cam,
        const World3DSnapshot& snap,
        int width, int height,
        float outMVP[16],
        float outRight[3],
        float outUp[3],
        float outFwd[3],
        float outCenter[3]
    ) const;
};
