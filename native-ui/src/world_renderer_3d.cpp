#include "world_renderer_3d.h"

#ifdef _WIN32
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#endif
#include <GL/gl.h>
#include <SDL.h>
#include <algorithm>
#include <cmath>
#include <cstring>

namespace {

// Minimal dynamic OpenGL 3.x loader via SDL_GL_GetProcAddress (portable, zero extra headers)
#ifndef GL_FRAMEBUFFER
#define GL_FRAMEBUFFER 0x8D40
#define GL_RENDERBUFFER 0x8D41
#define GL_COLOR_ATTACHMENT0 0x8CE0
#define GL_DEPTH_ATTACHMENT 0x8D00
#define GL_DEPTH_COMPONENT24 0x81A6
#define GL_FRAMEBUFFER_COMPLETE 0x8CD5
#define GL_FRAMEBUFFER_BINDING 0x8CA6
#define GL_ARRAY_BUFFER 0x8892
#define GL_STATIC_DRAW 0x88E4
#define GL_DYNAMIC_DRAW 0x88E8
#define GL_VERTEX_SHADER 0x8B31
#define GL_FRAGMENT_SHADER 0x8B30
#define GL_COMPILE_STATUS 0x8B81
#define GL_LINK_STATUS 0x8B82
#define GL_TEXTURE0 0x84C0
#define GL_CLAMP_TO_EDGE 0x812F
#define GL_CURRENT_PROGRAM 0x8B8D
#define GL_VERTEX_ARRAY_BINDING 0x85B5
#endif

struct GL3Funcs {
    bool loaded = false;
    bool ok = false;

    void (APIENTRY* GenFramebuffers)(GLsizei, GLuint*) = nullptr;
    void (APIENTRY* DeleteFramebuffers)(GLsizei, const GLuint*) = nullptr;
    void (APIENTRY* BindFramebuffer)(GLenum, GLuint) = nullptr;
    void (APIENTRY* FramebufferTexture2D)(GLenum, GLenum, GLenum, GLuint, GLint) = nullptr;
    GLenum (APIENTRY* CheckFramebufferStatus)(GLenum) = nullptr;
    void (APIENTRY* GenRenderbuffers)(GLsizei, GLuint*) = nullptr;
    void (APIENTRY* DeleteRenderbuffers)(GLsizei, const GLuint*) = nullptr;
    void (APIENTRY* BindRenderbuffer)(GLenum, GLuint) = nullptr;
    void (APIENTRY* RenderbufferStorage)(GLenum, GLenum, GLsizei, GLsizei) = nullptr;
    void (APIENTRY* FramebufferRenderbuffer)(GLenum, GLenum, GLenum, GLuint) = nullptr;

    GLuint (APIENTRY* CreateShader)(GLenum) = nullptr;
    void (APIENTRY* ShaderSource)(GLuint, GLsizei, const char* const*, const GLint*) = nullptr;
    void (APIENTRY* CompileShader)(GLuint) = nullptr;
    void (APIENTRY* GetShaderiv)(GLuint, GLenum, GLint*) = nullptr;
    void (APIENTRY* DeleteShader)(GLuint) = nullptr;

    GLuint (APIENTRY* CreateProgram)() = nullptr;
    void (APIENTRY* AttachShader)(GLuint, GLuint) = nullptr;
    void (APIENTRY* LinkProgram)(GLuint) = nullptr;
    void (APIENTRY* GetProgramiv)(GLuint, GLenum, GLint*) = nullptr;
    void (APIENTRY* UseProgram)(GLuint) = nullptr;
    void (APIENTRY* DeleteProgram)(GLuint) = nullptr;
    GLint (APIENTRY* GetUniformLocation)(GLuint, const char*) = nullptr;
    void (APIENTRY* UniformMatrix4fv)(GLint, GLsizei, GLboolean, const GLfloat*) = nullptr;
    void (APIENTRY* Uniform1i)(GLint, GLint) = nullptr;
    void (APIENTRY* Uniform1f)(GLint, GLfloat) = nullptr;
    void (APIENTRY* Uniform3f)(GLint, GLfloat, GLfloat, GLfloat) = nullptr;

    void (APIENTRY* GenVertexArrays)(GLsizei, GLuint*) = nullptr;
    void (APIENTRY* DeleteVertexArrays)(GLsizei, const GLuint*) = nullptr;
    void (APIENTRY* BindVertexArray)(GLuint) = nullptr;
    void (APIENTRY* GenBuffers)(GLsizei, GLuint*) = nullptr;
    void (APIENTRY* DeleteBuffers)(GLsizei, const GLuint*) = nullptr;
    void (APIENTRY* BindBuffer)(GLenum, GLuint) = nullptr;
    void (APIENTRY* BufferData)(GLenum, ptrdiff_t, const void*, GLenum) = nullptr;
    void (APIENTRY* EnableVertexAttribArray)(GLuint) = nullptr;
    void (APIENTRY* VertexAttribPointer)(GLuint, GLint, GLenum, GLboolean, GLsizei, const void*) = nullptr;
    void (APIENTRY* ActiveTexture)(GLenum) = nullptr;

    template <typename T>
    static bool loadFn(T& fn, const char* name) {
        fn = reinterpret_cast<T>(SDL_GL_GetProcAddress(name));
        return fn != nullptr;
    }

    bool ensureLoaded() {
        if (loaded) return ok;
        loaded = true;
        bool all = true;
        all &= loadFn(GenFramebuffers, "glGenFramebuffers");
        all &= loadFn(DeleteFramebuffers, "glDeleteFramebuffers");
        all &= loadFn(BindFramebuffer, "glBindFramebuffer");
        all &= loadFn(FramebufferTexture2D, "glFramebufferTexture2D");
        all &= loadFn(CheckFramebufferStatus, "glCheckFramebufferStatus");
        all &= loadFn(GenRenderbuffers, "glGenRenderbuffers");
        all &= loadFn(DeleteRenderbuffers, "glDeleteRenderbuffers");
        all &= loadFn(BindRenderbuffer, "glBindRenderbuffer");
        all &= loadFn(RenderbufferStorage, "glRenderbufferStorage");
        all &= loadFn(FramebufferRenderbuffer, "glFramebufferRenderbuffer");

        all &= loadFn(CreateShader, "glCreateShader");
        all &= loadFn(ShaderSource, "glShaderSource");
        all &= loadFn(CompileShader, "glCompileShader");
        all &= loadFn(GetShaderiv, "glGetShaderiv");
        all &= loadFn(DeleteShader, "glDeleteShader");

        all &= loadFn(CreateProgram, "glCreateProgram");
        all &= loadFn(AttachShader, "glAttachShader");
        all &= loadFn(LinkProgram, "glLinkProgram");
        all &= loadFn(GetProgramiv, "glGetProgramiv");
        all &= loadFn(UseProgram, "glUseProgram");
        all &= loadFn(DeleteProgram, "glDeleteProgram");
        all &= loadFn(GetUniformLocation, "glGetUniformLocation");
        all &= loadFn(UniformMatrix4fv, "glUniformMatrix4fv");
        all &= loadFn(Uniform1i, "glUniform1i");
        all &= loadFn(Uniform1f, "glUniform1f");
        all &= loadFn(Uniform3f, "glUniform3f");

        all &= loadFn(GenVertexArrays, "glGenVertexArrays");
        all &= loadFn(DeleteVertexArrays, "glDeleteVertexArrays");
        all &= loadFn(BindVertexArray, "glBindVertexArray");
        all &= loadFn(GenBuffers, "glGenBuffers");
        all &= loadFn(DeleteBuffers, "glDeleteBuffers");
        all &= loadFn(BindBuffer, "glBindBuffer");
        all &= loadFn(BufferData, "glBufferData");
        all &= loadFn(EnableVertexAttribArray, "glEnableVertexAttribArray");
        all &= loadFn(VertexAttribPointer, "glVertexAttribPointer");
        all &= loadFn(ActiveTexture, "glActiveTexture");

        ok = all;
        return ok;
    }
};

static GL3Funcs g_gl;

static GLuint compileProgram(const char* vsSrc, const char* fsSrc) {
    GLuint vs = g_gl.CreateShader(GL_VERTEX_SHADER);
    g_gl.ShaderSource(vs, 1, &vsSrc, nullptr);
    g_gl.CompileShader(vs);
    GLint ok = 0;
    g_gl.GetShaderiv(vs, GL_COMPILE_STATUS, &ok);
    if (!ok) { g_gl.DeleteShader(vs); return 0; }

    GLuint fs = g_gl.CreateShader(GL_FRAGMENT_SHADER);
    g_gl.ShaderSource(fs, 1, &fsSrc, nullptr);
    g_gl.CompileShader(fs);
    g_gl.GetShaderiv(fs, GL_COMPILE_STATUS, &ok);
    if (!ok) { g_gl.DeleteShader(vs); g_gl.DeleteShader(fs); return 0; }

    GLuint prog = g_gl.CreateProgram();
    g_gl.AttachShader(prog, vs);
    g_gl.AttachShader(prog, fs);
    g_gl.LinkProgram(prog);
    g_gl.GetProgramiv(prog, GL_LINK_STATUS, &ok);
    g_gl.DeleteShader(vs);
    g_gl.DeleteShader(fs);
    if (!ok) { g_gl.DeleteProgram(prog); return 0; }
    return prog;
}

static constexpr int ATLAS_COLS = 8;
static constexpr int ATLAS_ROWS = 16;
static constexpr int TILE_PX = 16;
static constexpr int ATLAS_W = ATLAS_COLS * TILE_PX; // 128
static constexpr int ATLAS_H = ATLAS_ROWS * TILE_PX; // 256

// Deterministic pixel hash for crisp Minecraft-style pixel art
static inline uint32_t pixHash(int x, int y, int seed) {
    uint32_t h = static_cast<uint32_t>(x) * 374761393u + static_cast<uint32_t>(y) * 668265263u + static_cast<uint32_t>(seed) * 1442695041u;
    h = (h ^ (h >> 13)) * 1274126177u;
    return h ^ (h >> 16);
}

static inline uint8_t clampByte(int v) {
    return static_cast<uint8_t>(std::max(0, std::min(255, v)));
}

static void setPx(std::vector<uint8_t>& img, int tileIdx, int px, int py, uint8_t r, uint8_t g, uint8_t b, uint8_t a = 255) {
    int tx = (tileIdx % ATLAS_COLS) * TILE_PX;
    int ty = (tileIdx / ATLAS_COLS) * TILE_PX;
    int x = tx + px;
    int y = ty + py;
    size_t off = static_cast<size_t>((y * ATLAS_W + x) * 4);
    img[off + 0] = r;
    img[off + 1] = g;
    img[off + 2] = b;
    img[off + 3] = a;
}

static void fillNoiseTile(std::vector<uint8_t>& img, int tileIdx, int r, int g, int b, int variance, int seed, uint8_t alpha = 255) {
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            int n = static_cast<int>(pixHash(x, y, seed) % (variance * 2 + 1)) - variance;
            setPx(img, tileIdx, x, y, clampByte(r + n), clampByte(g + n), clampByte(b + n), alpha);
        }
    }
}

// Tile index mapping for top / side / bottom per matId (1..62)
// Special extra tiles occupy indices 64..70:
// 64 = grass_side, 65 = log_top, 66 = chest_top, 67 = piston_top, 68 = hopper_top, 69 = observer_top, 70 = farmland_top
static int tileForFace(uint8_t matId, int face) {
    // face: 0=+Y(top), 1=-Y(bottom), 2=+X, 3=-X, 4=+Z, 5=-Z
    if (matId == 1) { // grass_block
        if (face == 0) return 1;
        if (face == 1) return 2;
        return 64; // dirt + lush grass fringe!
    }
    if (matId == 3) { // farmland
        if (face == 0) return 70;
        return 2;
    }
    if (matId == 11) { // log
        if (face == 0 || face == 1) return 65;
        return 11;
    }
    if (matId == 18) { // chest
        if (face == 0 || face == 1) return 66;
        return 18;
    }
    if (matId == 19) { // hopper
        if (face == 0) return 68;
        return 19;
    }
    if (matId == 20) { // piston
        if (face == 0) return 67;
        return 20;
    }
    if (matId == 21) { // observer/machine
        if (face == 0) return 69;
        return 21;
    }
    return (matId < 63) ? static_cast<int>(matId) : 4;
}

static bool isTranslucentMat(uint8_t m) {
    return (m == 14 || m == 15 || m == 16);
}

static bool isEmissiveMat(uint8_t m) {
    return (m == 17 || m == 23 || m == 22);
}

struct BlockVert {
    float x, y, z;
    float u, v;
    float shade;
    float emissive;
};

struct ColorVert {
    float x, y, z;
    float r, g, b, a;
};

static void emitFaceQuad(
    std::vector<BlockVert>& dst,
    float bx, float by, float bz,
    float sx, float sy, float sz,
    int face,
    int tileIdx,
    float emissive
) {
    const float u0 = static_cast<float>(tileIdx % ATLAS_COLS) / static_cast<float>(ATLAS_COLS);
    const float v0 = static_cast<float>(tileIdx / ATLAS_COLS) / static_cast<float>(ATLAS_ROWS);
    const float du = 1.0f / static_cast<float>(ATLAS_COLS);
    const float dv = 1.0f / static_cast<float>(ATLAS_ROWS);
    // Tiny inset to avoid atlas bleeding
    const float eps = 0.0005f;
    const float ua = u0 + eps, ub = u0 + du - eps;
    const float va = v0 + eps, vb = v0 + dv - eps;

    // Classic Minecraft directional face shading (bright top, crisp side contrast!)
    static const float faceShade[6] = { 1.00f, 0.56f, 0.78f, 0.72f, 0.88f, 0.82f };
    float sh = faceShade[face];

    float x0 = bx, x1 = bx + sx;
    float y0 = by, y1 = by + sy;
    float z0 = bz, z1 = bz + sz;

    BlockVert q[4];
    switch (face) {
        case 0: // +Y (top)
            q[0] = { x0, y1, z0, ua, va, sh, emissive };
            q[1] = { x0, y1, z1, ua, vb, sh, emissive };
            q[2] = { x1, y1, z1, ub, vb, sh, emissive };
            q[3] = { x1, y1, z0, ub, va, sh, emissive };
            break;
        case 1: // -Y (bottom)
            q[0] = { x0, y0, z1, ua, va, sh, emissive };
            q[1] = { x0, y0, z0, ua, vb, sh, emissive };
            q[2] = { x1, y0, z0, ub, vb, sh, emissive };
            q[3] = { x1, y0, z1, ub, va, sh, emissive };
            break;
        case 2: // +X (east)
            q[0] = { x1, y1, z1, ua, va, sh, emissive };
            q[1] = { x1, y0, z1, ua, vb, sh, emissive };
            q[2] = { x1, y0, z0, ub, vb, sh, emissive };
            q[3] = { x1, y1, z0, ub, va, sh, emissive };
            break;
        case 3: // -X (west)
            q[0] = { x0, y1, z0, ua, va, sh, emissive };
            q[1] = { x0, y0, z0, ua, vb, sh, emissive };
            q[2] = { x0, y0, z1, ub, vb, sh, emissive };
            q[3] = { x0, y1, z1, ub, va, sh, emissive };
            break;
        case 4: // +Z (south)
            q[0] = { x0, y1, z1, ua, va, sh, emissive };
            q[1] = { x0, y0, z1, ua, vb, sh, emissive };
            q[2] = { x1, y0, z1, ub, vb, sh, emissive };
            q[3] = { x1, y1, z1, ub, va, sh, emissive };
            break;
        default: // 5: -Z (north)
            q[0] = { x1, y1, z0, ua, va, sh, emissive };
            q[1] = { x1, y0, z0, ua, vb, sh, emissive };
            q[2] = { x0, y0, z0, ub, vb, sh, emissive };
            q[3] = { x0, y1, z0, ub, va, sh, emissive };
            break;
    }

    dst.push_back(q[0]); dst.push_back(q[1]); dst.push_back(q[2]);
    dst.push_back(q[0]); dst.push_back(q[2]); dst.push_back(q[3]);
}

static void emitColoredBox(
    std::vector<ColorVert>& dst,
    float cx, float cy, float cz,
    float hx, float hy, float hz,
    float yawRad,
    float r, float g, float b, float a
) {
    float c = std::cos(yawRad), s = std::sin(yawRad);
    auto rot = [&](float lx, float ly, float lz, float& ox, float& oy, float& oz) {
        ox = cx + lx * c - lz * s;
        oy = cy + ly;
        oz = cz + lx * s + lz * c;
    };

    const float corners[8][3] = {
        { -hx, -hy, -hz }, {  hx, -hy, -hz }, {  hx,  hy, -hz }, { -hx,  hy, -hz },
        { -hx, -hy,  hz }, {  hx, -hy,  hz }, {  hx,  hy,  hz }, { -hx,  hy,  hz }
    };
    float p[8][3];
    for (int i = 0; i < 8; ++i) rot(corners[i][0], corners[i][1], corners[i][2], p[i][0], p[i][1], p[i][2]);

    static const int faces[6][4] = {
        { 3, 7, 6, 2 }, // +Y
        { 4, 0, 1, 5 }, // -Y
        { 6, 5, 1, 2 }, // +X
        { 3, 0, 4, 7 }, // -X
        { 7, 4, 5, 6 }, // +Z
        { 2, 1, 0, 3 }  // -Z
    };
    static const float sh[6] = { 1.0f, 0.55f, 0.78f, 0.72f, 0.88f, 0.82f };

    for (int f = 0; f < 6; ++f) {
        float cr = r * sh[f], cg = g * sh[f], cb = b * sh[f];
        ColorVert v[4];
        for (int k = 0; k < 4; ++k) {
            int idx = faces[f][k];
            v[k] = { p[idx][0], p[idx][1], p[idx][2], cr, cg, cb, a };
        }
        dst.push_back(v[0]); dst.push_back(v[1]); dst.push_back(v[2]);
        dst.push_back(v[0]); dst.push_back(v[2]); dst.push_back(v[3]);
    }
}

static void emitWireBox(
    std::vector<ColorVert>& lines,
    float x0, float y0, float z0,
    float x1, float y1, float z1,
    float r, float g, float b, float a
) {
    auto seg = [&](float ax, float ay, float az, float bx, float by, float bz) {
        lines.push_back({ ax, ay, az, r, g, b, a });
        lines.push_back({ bx, by, bz, r, g, b, a });
    };
    // Bottom ring
    seg(x0, y0, z0, x1, y0, z0); seg(x1, y0, z0, x1, y0, z1);
    seg(x1, y0, z1, x0, y0, z1); seg(x0, y0, z1, x0, y0, z0);
    // Top ring
    seg(x0, y1, z0, x1, y1, z0); seg(x1, y1, z0, x1, y1, z1);
    seg(x1, y1, z1, x0, y1, z1); seg(x0, y1, z1, x0, y1, z0);
    // Verticals
    seg(x0, y0, z0, x0, y1, z0); seg(x1, y0, z0, x1, y1, z0);
    seg(x1, y0, z1, x1, y1, z1); seg(x0, y0, z1, x0, y1, z1);
}

static std::string lowerSkinKey(const std::string& s) {
    std::string out = s;
    for (char& c : out) {
        if (c >= 'A' && c <= 'Z') c = static_cast<char>(c - 'A' + 'a');
    }
    return out;
}

static void emitSkinBox(
    std::vector<BlockVert>& dst,
    float px, float py, float pz,
    float localX, float localY, float localZ,
    float hx, float hy, float hz,
    float yawRad,
    int tx, int ty, int bw, int bh, int bd,
    int texW, int texH
) {
    const float c = std::cos(yawRad), s = std::sin(yawRad);
    const float invW = 1.0f / static_cast<float>(texW);
    const float invH = 1.0f / static_cast<float>(texH);

    auto xform = [&](float lx, float ly, float lz, float& ox, float& oy, float& oz) {
        float rx = localX + lx;
        float ry = localY + ly;
        float rz = localZ + lz;
        ox = px + rx * c - rz * s;
        oy = py + ry;
        oz = pz + rx * s + rz * c;
    };

    const float corners[8][3] = {
        { -hx, -hy, -hz }, {  hx, -hy, -hz }, {  hx,  hy, -hz }, { -hx,  hy, -hz },
        { -hx, -hy,  hz }, {  hx, -hy,  hz }, {  hx,  hy,  hz }, { -hx,  hy,  hz }
    };
    float p[8][3];
    for (int i = 0; i < 8; ++i) xform(corners[i][0], corners[i][1], corners[i][2], p[i][0], p[i][1], p[i][2]);

    // Official Minecraft skin UV layout for box (bw, bh, bd) at (tx, ty):
    // 0:+Y(Top), 1:-Y(Bottom), 2:-X(Char Right), 3:+Z(Front), 4:+X(Char Left), 5:-Z(Back)
    struct FaceSpec {
        int idx[4];
        int u, v, w, h;
        float shade;
    };
    const FaceSpec faces[6] = {
        { { 3, 7, 6, 2 }, tx + bd,             ty,      bw, bd, 1.00f }, // +Y Top
        { { 4, 0, 1, 5 }, tx + bd + bw,        ty,      bw, bd, 0.62f }, // -Y Bottom
        { { 3, 0, 4, 7 }, tx,                  ty + bd, bd, bh, 0.80f }, // -X Right side
        { { 7, 4, 5, 6 }, tx + bd,             ty + bd, bw, bh, 0.94f }, // +Z Front face
        { { 6, 5, 1, 2 }, tx + bd + bw,        ty + bd, bd, bh, 0.80f }, // +X Left side
        { { 2, 1, 0, 3 }, tx + bd + bw + bd,   ty + bd, bw, bh, 0.84f }  // -Z Back
    };

    const float epsU = 0.0005f;
    const float epsV = 0.0005f;

    for (int f = 0; f < 6; ++f) {
        const auto& fs = faces[f];
        float u0 = static_cast<float>(fs.u) * invW + epsU;
        float v0 = static_cast<float>(fs.v) * invH + epsV;
        float u1 = static_cast<float>(fs.u + fs.w) * invW - epsU;
        float v1 = static_cast<float>(fs.v + fs.h) * invH - epsV;
        const float uvs[4][2] = { { u0, v0 }, { u0, v1 }, { u1, v1 }, { u1, v0 } };

        BlockVert q[4];
        for (int k = 0; k < 4; ++k) {
            int ci = fs.idx[k];
            q[k] = { p[ci][0], p[ci][1], p[ci][2], uvs[k][0], uvs[k][1], fs.shade, 0.0f };
        }
        dst.push_back(q[0]); dst.push_back(q[1]); dst.push_back(q[2]);
        dst.push_back(q[0]); dst.push_back(q[2]); dst.push_back(q[3]);
    }
}

static void emitSkinnedPlayerAvatar(
    std::vector<BlockVert>& dst,
    float x, float y, float z,
    float yawDeg,
    int texW, int texH
) {
    // Bedrock yaw=0 faces +Z, yaw=90 faces -X -> local (0,0,+1) rotates to (-sin(yaw), cos(yaw))
    const float rad = yawDeg * 3.14159265f / 180.0f;
    const float P = 0.06f; // 1 skin pixel = 0.06 blocks (total height 32*0.06 = 1.92 blocks, crisp on map)
    const float ov = 0.022f; // 2nd-layer hat/jacket/sleeve/pants inflation
    const bool modern64 = (texH >= 64);

    // Base layer
    // Right Leg (-X) & Left Leg (+X)
    emitSkinBox(dst, x, y, z, -2.0f * P,  6.0f * P, 0.0f, 2.0f * P, 6.0f * P, 2.0f * P, rad, 0, 16, 4, 12, 4, texW, texH);
    emitSkinBox(dst, x, y, z,  2.0f * P,  6.0f * P, 0.0f, 2.0f * P, 6.0f * P, 2.0f * P, rad,
                modern64 ? 16 : 0, modern64 ? 48 : 16, 4, 12, 4, texW, texH);
    // Torso
    emitSkinBox(dst, x, y, z,  0.0f,     18.0f * P, 0.0f, 4.0f * P, 6.0f * P, 2.0f * P, rad, 16, 16, 8, 12, 4, texW, texH);
    // Right Arm (-X) & Left Arm (+X)
    emitSkinBox(dst, x, y, z, -6.0f * P, 18.0f * P, 0.0f, 2.0f * P, 6.0f * P, 2.0f * P, rad, 40, 16, 4, 12, 4, texW, texH);
    emitSkinBox(dst, x, y, z,  6.0f * P, 18.0f * P, 0.0f, 2.0f * P, 6.0f * P, 2.0f * P, rad,
                modern64 ? 32 : 40, modern64 ? 48 : 16, 4, 12, 4, texW, texH);
    // Head
    emitSkinBox(dst, x, y, z,  0.0f,     28.0f * P, 0.0f, 4.0f * P, 4.0f * P, 4.0f * P, rad, 0, 0, 8, 8, 8, texW, texH);

    // Outer overlay layer (Hat always exists in 64x32 & 64x64; Jacket/Sleeves/Pants in 64x64)
    emitSkinBox(dst, x, y, z,  0.0f,     28.0f * P, 0.0f, 4.0f * P + ov, 4.0f * P + ov, 4.0f * P + ov, rad, 32, 0, 8, 8, 8, texW, texH);
    if (modern64) {
        emitSkinBox(dst, x, y, z, -2.0f * P,  6.0f * P, 0.0f, 2.0f * P + ov * 0.7f, 6.0f * P + ov * 0.7f, 2.0f * P + ov * 0.7f, rad, 0, 32, 4, 12, 4, texW, texH);
        emitSkinBox(dst, x, y, z,  2.0f * P,  6.0f * P, 0.0f, 2.0f * P + ov * 0.7f, 6.0f * P + ov * 0.7f, 2.0f * P + ov * 0.7f, rad, 0, 48, 4, 12, 4, texW, texH);
        emitSkinBox(dst, x, y, z,  0.0f,     18.0f * P, 0.0f, 4.0f * P + ov * 0.8f, 6.0f * P + ov * 0.8f, 2.0f * P + ov * 0.8f, rad, 16, 32, 8, 12, 4, texW, texH);
        emitSkinBox(dst, x, y, z, -6.0f * P, 18.0f * P, 0.0f, 2.0f * P + ov * 0.7f, 6.0f * P + ov * 0.7f, 2.0f * P + ov * 0.7f, rad, 40, 32, 4, 12, 4, texW, texH);
        emitSkinBox(dst, x, y, z,  6.0f * P, 18.0f * P, 0.0f, 2.0f * P + ov * 0.7f, 6.0f * P + ov * 0.7f, 2.0f * P + ov * 0.7f, rad, 48, 48, 4, 12, 4, texW, texH);
    }
}

static void emitFootRing(
    std::vector<ColorVert>& lines,
    float x, float y, float z,
    float radius,
    float r, float g, float b, float a
) {
    const int segs = 16;
    const float ry = y + 0.06f;
    for (int i = 0; i < segs; ++i) {
        float a0 = (static_cast<float>(i) / segs) * 6.2831853f;
        float a1 = (static_cast<float>(i + 1) / segs) * 6.2831853f;
        lines.push_back({ x + std::cos(a0) * radius, ry, z + std::sin(a0) * radius, r, g, b, a });
        lines.push_back({ x + std::cos(a1) * radius, ry, z + std::sin(a1) * radius, r, g, b, a });
    }
}

static void emitPlayerAvatar(
    std::vector<ColorVert>& dst,
    float x, float y, float z,
    float yawDeg,
    float shirtR, float shirtG, float shirtB,
    bool isSelf
) {
    // Bedrock yaw=0 faces +Z, yaw=90 faces -X
    float rad = yawDeg * 3.14159265f / 180.0f;
    // Legs (dark jeans)
    emitColoredBox(dst, x, y + 0.36f, z, 0.22f, 0.36f, 0.14f, rad, 0.18f, 0.22f, 0.34f, 1.0f);
    // Torso (red/accent shirt like the Factorio video avatar!)
    emitColoredBox(dst, x, y + 1.02f, z, 0.24f, 0.34f, 0.15f, rad, shirtR, shirtG, shirtB, 1.0f);
    // Arms
    float c = std::cos(rad), s = std::sin(rad);
    emitColoredBox(dst, x - 0.34f * c, y + 1.00f, z - 0.34f * s, 0.10f, 0.32f, 0.12f, rad, shirtR * 0.85f, shirtG * 0.85f, shirtB * 0.85f, 1.0f);
    emitColoredBox(dst, x + 0.34f * c, y + 1.00f, z + 0.34f * s, 0.10f, 0.32f, 0.12f, rad, shirtR * 0.85f, shirtG * 0.85f, shirtB * 0.85f, 1.0f);
    // Head (skin tone)
    emitColoredBox(dst, x, y + 1.58f, z, 0.23f, 0.23f, 0.23f, rad, 0.90f, 0.72f, 0.56f, 1.0f);
    // Hair cap (rich brown hair on top!)
    emitColoredBox(dst, x, y + 1.77f, z, 0.245f, 0.065f, 0.245f, rad, 0.26f, 0.15f, 0.09f, 1.0f);
    // Facing visor / beacon indicator on front (+Z in local space)
    if (isSelf) {
        float fx = x + 0.24f * (-std::sin(yawDeg * 3.14159265f / 180.0f));
        float fz = z + 0.24f * (std::cos(yawDeg * 3.14159265f / 180.0f));
        emitColoredBox(dst, fx, y + 1.60f, fz, 0.14f, 0.05f, 0.05f, rad, 0.15f, 0.92f, 1.0f, 1.0f);
    }
}

static void mat4Mul(const float a[16], const float b[16], float out[16]) {
    float r[16];
    for (int c = 0; c < 4; ++c) {
        for (int row = 0; row < 4; ++row) {
            r[c * 4 + row] =
                a[0 * 4 + row] * b[c * 4 + 0] +
                a[1 * 4 + row] * b[c * 4 + 1] +
                a[2 * 4 + row] * b[c * 4 + 2] +
                a[3 * 4 + row] * b[c * 4 + 3];
        }
    }
    std::memcpy(out, r, sizeof(r));
}

} // namespace

WorldRenderer3D::~WorldRenderer3D() {
    shutdown();
}

bool WorldRenderer3D::init() {
    if (initialized_) return gl_ok_;
    initialized_ = true;
    if (!g_gl.ensureLoaded()) {
        gl_ok_ = false;
        return false;
    }

    const char* blockVS = R"(#version 130
in vec3 aPos;
in vec2 aUV;
in float aShade;
in float aEmissive;
uniform mat4 uMVP;
uniform float uHeightStrength;
out vec2 vUV;
out float vShade;
out float vEmissive;
out float vHeightTint;
void main() {
    gl_Position = uMVP * vec4(aPos, 1.0);
    vUV = aUV;
    vShade = aShade;
    vEmissive = aEmissive;
    float h = clamp(0.92 + aPos.y * 0.0085, 0.72, 1.16);
    vHeightTint = mix(1.0, h, uHeightStrength);
}
)";
    const char* blockFS = R"(#version 130
in vec2 vUV;
in float vShade;
in float vEmissive;
in float vHeightTint;
uniform sampler2D uAtlas;
uniform vec3 uAmbient;
out vec4 FragColor;
void main() {
    vec4 tex = texture(uAtlas, vUV);
    if (tex.a < 0.05) discard;
    float light = mix(vShade * vHeightTint, 1.08, vEmissive);
    vec3 col = tex.rgb * light * mix(uAmbient, vec3(1.0), vEmissive);
    FragColor = vec4(col, tex.a);
}
)";

    const char* colorVS = R"(#version 130
in vec3 aPos;
in vec4 aColor;
uniform mat4 uMVP;
out vec4 vColor;
void main() {
    gl_Position = uMVP * vec4(aPos, 1.0);
    vColor = aColor;
}
)";
    const char* colorFS = R"(#version 130
in vec4 vColor;
out vec4 FragColor;
void main() {
    FragColor = vColor;
}
)";

    block_prog_ = compileProgram(blockVS, blockFS);
    color_prog_ = compileProgram(colorVS, colorFS);
    if (!block_prog_ || !color_prog_) {
        gl_ok_ = false;
        return false;
    }

    buildProceduralAtlas();

    g_gl.GenVertexArrays(1, &opaque_vao_);
    g_gl.GenBuffers(1, &opaque_vbo_);
    g_gl.BindVertexArray(opaque_vao_);
    g_gl.BindBuffer(GL_ARRAY_BUFFER, opaque_vbo_);
    g_gl.EnableVertexAttribArray(0);
    g_gl.VertexAttribPointer(0, 3, GL_FLOAT, GL_FALSE, sizeof(BlockVert), (void*)0);
    g_gl.EnableVertexAttribArray(1);
    g_gl.VertexAttribPointer(1, 2, GL_FLOAT, GL_FALSE, sizeof(BlockVert), (void*)(3 * sizeof(float)));
    g_gl.EnableVertexAttribArray(2);
    g_gl.VertexAttribPointer(2, 1, GL_FLOAT, GL_FALSE, sizeof(BlockVert), (void*)(5 * sizeof(float)));
    g_gl.EnableVertexAttribArray(3);
    g_gl.VertexAttribPointer(3, 1, GL_FLOAT, GL_FALSE, sizeof(BlockVert), (void*)(6 * sizeof(float)));

    g_gl.GenVertexArrays(1, &trans_vao_);
    g_gl.GenBuffers(1, &trans_vbo_);
    g_gl.BindVertexArray(trans_vao_);
    g_gl.BindBuffer(GL_ARRAY_BUFFER, trans_vbo_);
    g_gl.EnableVertexAttribArray(0);
    g_gl.VertexAttribPointer(0, 3, GL_FLOAT, GL_FALSE, sizeof(BlockVert), (void*)0);
    g_gl.EnableVertexAttribArray(1);
    g_gl.VertexAttribPointer(1, 2, GL_FLOAT, GL_FALSE, sizeof(BlockVert), (void*)(3 * sizeof(float)));
    g_gl.EnableVertexAttribArray(2);
    g_gl.VertexAttribPointer(2, 1, GL_FLOAT, GL_FALSE, sizeof(BlockVert), (void*)(5 * sizeof(float)));
    g_gl.EnableVertexAttribArray(3);
    g_gl.VertexAttribPointer(3, 1, GL_FLOAT, GL_FALSE, sizeof(BlockVert), (void*)(6 * sizeof(float)));

    g_gl.GenVertexArrays(1, &dyn_vao_);
    g_gl.GenBuffers(1, &dyn_vbo_);
    g_gl.BindVertexArray(dyn_vao_);
    g_gl.BindBuffer(GL_ARRAY_BUFFER, dyn_vbo_);
    g_gl.EnableVertexAttribArray(0);
    g_gl.VertexAttribPointer(0, 3, GL_FLOAT, GL_FALSE, sizeof(ColorVert), (void*)0);
    g_gl.EnableVertexAttribArray(1);
    g_gl.VertexAttribPointer(1, 4, GL_FLOAT, GL_FALSE, sizeof(ColorVert), (void*)(3 * sizeof(float)));

    g_gl.GenVertexArrays(1, &line_vao_);
    g_gl.GenBuffers(1, &line_vbo_);
    g_gl.BindVertexArray(line_vao_);
    g_gl.BindBuffer(GL_ARRAY_BUFFER, line_vbo_);
    g_gl.EnableVertexAttribArray(0);
    g_gl.VertexAttribPointer(0, 3, GL_FLOAT, GL_FALSE, sizeof(ColorVert), (void*)0);
    g_gl.EnableVertexAttribArray(1);
    g_gl.VertexAttribPointer(1, 4, GL_FLOAT, GL_FALSE, sizeof(ColorVert), (void*)(3 * sizeof(float)));

    g_gl.GenVertexArrays(1, &skin_vao_);
    g_gl.GenBuffers(1, &skin_vbo_);
    g_gl.BindVertexArray(skin_vao_);
    g_gl.BindBuffer(GL_ARRAY_BUFFER, skin_vbo_);
    g_gl.EnableVertexAttribArray(0);
    g_gl.VertexAttribPointer(0, 3, GL_FLOAT, GL_FALSE, sizeof(BlockVert), (void*)0);
    g_gl.EnableVertexAttribArray(1);
    g_gl.VertexAttribPointer(1, 2, GL_FLOAT, GL_FALSE, sizeof(BlockVert), (void*)(3 * sizeof(float)));
    g_gl.EnableVertexAttribArray(2);
    g_gl.VertexAttribPointer(2, 1, GL_FLOAT, GL_FALSE, sizeof(BlockVert), (void*)(5 * sizeof(float)));
    g_gl.EnableVertexAttribArray(3);
    g_gl.VertexAttribPointer(3, 1, GL_FLOAT, GL_FALSE, sizeof(BlockVert), (void*)(6 * sizeof(float)));

    g_gl.BindVertexArray(0);
    g_gl.BindBuffer(GL_ARRAY_BUFFER, 0);

    gl_ok_ = true;
    return true;
}

void WorldRenderer3D::shutdown() {
    if (!gl_ok_) return;
    if (fbo_) g_gl.DeleteFramebuffers(1, &fbo_);
    if (depth_rbo_) g_gl.DeleteRenderbuffers(1, &depth_rbo_);
    if (color_tex_) glDeleteTextures(1, &color_tex_);
    if (atlas_tex_) glDeleteTextures(1, &atlas_tex_);
    if (block_prog_) g_gl.DeleteProgram(block_prog_);
    if (color_prog_) g_gl.DeleteProgram(color_prog_);
    if (opaque_vao_) g_gl.DeleteVertexArrays(1, &opaque_vao_);
    if (opaque_vbo_) g_gl.DeleteBuffers(1, &opaque_vbo_);
    if (trans_vao_) g_gl.DeleteVertexArrays(1, &trans_vao_);
    if (trans_vbo_) g_gl.DeleteBuffers(1, &trans_vbo_);
    if (dyn_vao_) g_gl.DeleteVertexArrays(1, &dyn_vao_);
    if (dyn_vbo_) g_gl.DeleteBuffers(1, &dyn_vbo_);
    if (line_vao_) g_gl.DeleteVertexArrays(1, &line_vao_);
    if (line_vbo_) g_gl.DeleteBuffers(1, &line_vbo_);
    if (skin_vao_) g_gl.DeleteVertexArrays(1, &skin_vao_);
    if (skin_vbo_) g_gl.DeleteBuffers(1, &skin_vbo_);
    for (auto& kv : skin_textures_) {
        if (kv.second.glTex) glDeleteTextures(1, &kv.second.glTex);
    }
    skin_textures_.clear();
    fbo_ = depth_rbo_ = color_tex_ = atlas_tex_ = 0;
    block_prog_ = color_prog_ = 0;
    opaque_vao_ = opaque_vbo_ = trans_vao_ = trans_vbo_ = dyn_vao_ = dyn_vbo_ = line_vao_ = line_vbo_ = skin_vao_ = skin_vbo_ = 0;
    gl_ok_ = false;
    initialized_ = false;
}

bool WorldRenderer3D::ensureFbo(int w, int h) {
    w = std::max(64, std::min(2560, w));
    h = std::max(64, std::min(1600, h));
    if (fbo_ && color_tex_ && depth_rbo_ && fbo_w_ == w && fbo_h_ == h) return true;

    if (fbo_) { g_gl.DeleteFramebuffers(1, &fbo_); fbo_ = 0; }
    if (depth_rbo_) { g_gl.DeleteRenderbuffers(1, &depth_rbo_); depth_rbo_ = 0; }
    if (color_tex_) { glDeleteTextures(1, &color_tex_); color_tex_ = 0; }

    g_gl.GenFramebuffers(1, &fbo_);
    g_gl.BindFramebuffer(GL_FRAMEBUFFER, fbo_);

    glGenTextures(1, &color_tex_);
    glBindTexture(GL_TEXTURE_2D, color_tex_);
    glTexImage2D(GL_TEXTURE_2D, 0, GL_RGBA, w, h, 0, GL_RGBA, GL_UNSIGNED_BYTE, nullptr);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
    g_gl.FramebufferTexture2D(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, color_tex_, 0);

    g_gl.GenRenderbuffers(1, &depth_rbo_);
    g_gl.BindRenderbuffer(GL_RENDERBUFFER, depth_rbo_);
    g_gl.RenderbufferStorage(GL_RENDERBUFFER, GL_DEPTH_COMPONENT24, w, h);
    g_gl.FramebufferRenderbuffer(GL_FRAMEBUFFER, GL_DEPTH_ATTACHMENT, GL_RENDERBUFFER, depth_rbo_);

    bool ok = (g_gl.CheckFramebufferStatus(GL_FRAMEBUFFER) == GL_FRAMEBUFFER_COMPLETE);
    g_gl.BindFramebuffer(GL_FRAMEBUFFER, 0);
    fbo_w_ = w;
    fbo_h_ = h;
    return ok;
}

void WorldRenderer3D::buildProceduralAtlas() {
    std::vector<uint8_t> img(ATLAS_W * ATLAS_H * 4, 255);

    // 1: Grass Top (vibrant Factorio-Minecraft meadow green!)
    fillNoiseTile(img, 1, 114, 174, 68, 13, 101);
    // 2: Dirt
    fillNoiseTile(img, 2, 134, 96, 67, 14, 102);
    // 3: Farmland side/mud
    fillNoiseTile(img, 3, 98, 66, 44, 12, 103);
    // 4: Stone
    fillNoiseTile(img, 4, 130, 132, 136, 11, 104);
    // 5: Cobblestone (blocky mortar cracks)
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            bool mortar = ((y % 4 == 0) || ((x + (y / 4) * 3) % 5 == 0));
            int base = mortar ? 86 : 132;
            int n = static_cast<int>(pixHash(x, y, 105) % 21) - 10;
            setPx(img, 5, x, y, clampByte(base + n), clampByte(base + n), clampByte(base + n + 2));
        }
    }
    // 6: Stone Bricks (crisp horizontal brick courses like sugarcane farm!)
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            bool hMortar = (y == 0 || y == 8);
            bool vMortar = ((y < 8 && x == 0) || (y >= 8 && x == 8));
            int base = (hMortar || vMortar) ? 84 : 138;
            int n = static_cast<int>(pixHash(x, y, 106) % 15) - 7;
            setPx(img, 6, x, y, clampByte(base + n), clampByte(base + n), clampByte(base + n + 3));
        }
    }
    // 7: Deepslate / Blackstone
    fillNoiseTile(img, 7, 68, 70, 78, 12, 107);
    // 8: Sand / Sandstone
    fillNoiseTile(img, 8, 222, 206, 152, 10, 108);
    // 9: Gravel / Clay
    fillNoiseTile(img, 9, 134, 130, 128, 18, 109);
    // 10: Wood Planks (horizontal boards)
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            bool seam = (y % 4 == 0);
            int n = static_cast<int>(pixHash(x / 2, y, 110) % 15) - 7;
            int r = (seam ? 126 : 168) + n;
            int g = (seam ? 96 : 132) + n;
            int b = (seam ? 58 : 82) + n;
            setPx(img, 10, x, y, clampByte(r), clampByte(g), clampByte(b));
        }
    }
    // 11: Log Bark (vertical wood strips)
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            int stripe = (x % 3 == 0) ? -14 : 6;
            int n = static_cast<int>(pixHash(x, y / 2, 111) % 13) - 6;
            setPx(img, 11, x, y, clampByte(106 + stripe + n), clampByte(82 + stripe + n), clampByte(52 + stripe + n));
        }
    }
    // 12: Leaves
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            int h = static_cast<int>(pixHash(x, y, 112) % 100);
            bool dark = h < 32;
            setPx(img, 12, x, y, dark ? 52 : 76, dark ? 116 : 154, dark ? 38 : 54, 255);
        }
    }
    // 13: Sugarcane / Crops (bright lush green stalks!)
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            bool stalk = (x % 4 == 1 || x % 4 == 2);
            int n = static_cast<int>(pixHash(x, y, 113) % 17) - 8;
            setPx(img, 13, x, y, clampByte((stalk ? 126 : 82) + n), clampByte((stalk ? 210 : 160) + n), clampByte((stalk ? 78 : 52) + n));
        }
    }
    // 14: GLASS — crisp bright white-cyan frame + diagonal specular streaks + true transparency!
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            bool border = (x == 0 || x == 15 || y == 0 || y == 15);
            bool shine = ((x == 2 && y == 3) || (x == 3 && y == 2) || (x == 12 && y == 13) || (x == 13 && y == 12));
            if (border) {
                setPx(img, 14, x, y, 224, 245, 255, 232);
            } else if (shine) {
                setPx(img, 14, x, y, 240, 252, 255, 195);
            } else {
                setPx(img, 14, x, y, 180, 225, 245, 42);
            }
        }
    }
    // 15: WATER — deep vivid Minecraft translucent blue with wave ripples
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            bool wave = ((x + y) % 6 == 0);
            int n = static_cast<int>(pixHash(x, y, 115) % 13) - 6;
            setPx(img, 15, x, y, clampByte((wave ? 64 : 44) + n), clampByte((wave ? 142 : 112) + n), clampByte((wave ? 245 : 226) + n), 182);
        }
    }
    // 16: ICE — translucent frost cyan
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            bool streak = ((x - y + 16) % 7 == 0);
            setPx(img, 16, x, y, streak ? 198 : 148, streak ? 232 : 204, 252, 192);
        }
    }
    // 17: LAVA — bright molten orange-yellow glowing magma cells!
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            int h = static_cast<int>(pixHash(x / 2, y / 2, 117) % 100);
            if (h > 78) setPx(img, 17, x, y, 255, 218, 72);
            else if (h > 35) setPx(img, 17, x, y, 252, 128, 24);
            else setPx(img, 17, x, y, 218, 62, 16);
        }
    }
    // 18: CHEST side (warm oak wood + dark iron rim + bright gold latch!)
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            bool rim = (x == 0 || x == 15 || y == 0 || y == 15 || y == 5);
            bool latch = (x >= 6 && x <= 9 && y >= 4 && y <= 7);
            if (latch) setPx(img, 18, x, y, 244, 208, 78);
            else if (rim) setPx(img, 18, x, y, 76, 52, 26);
            else {
                int n = static_cast<int>(pixHash(x, y, 118) % 13) - 6;
                setPx(img, 18, x, y, clampByte(178 + n), clampByte(126 + n), clampByte(48 + n));
            }
        }
    }
    // 19: HOPPER side (dark metallic iron steel)
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            bool rim = (y <= 3 || x == 0 || x == 15);
            int base = rim ? 88 : 66;
            int n = static_cast<int>(pixHash(x, y, 119) % 11) - 5;
            setPx(img, 19, x, y, clampByte(base + n), clampByte(base + n), clampByte(base + n + 4));
        }
    }
    // 20: PISTON side (wood top band + stone body + dark iron clasp)
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            int n = static_cast<int>(pixHash(x, y, 120) % 13) - 6;
            if (y < 4) setPx(img, 20, x, y, clampByte(176 + n), clampByte(142 + n), clampByte(88 + n));
            else if (y == 4 || y == 5) setPx(img, 20, x, y, 74, 74, 78);
            else setPx(img, 20, x, y, clampByte(118 + n), clampByte(120 + n), clampByte(124 + n));
        }
    }
    // 21: OBSERVER / MACHINE side (dark stone + glowing red indicator!)
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            bool dot = (x >= 6 && x <= 9 && y >= 6 && y <= 9);
            bool rim = (x == 0 || x == 15 || y == 0 || y == 15);
            if (dot) setPx(img, 21, x, y, 232, 46, 46);
            else if (rim) setPx(img, 21, x, y, 56, 58, 64);
            else {
                int n = static_cast<int>(pixHash(x, y, 121) % 15) - 7;
                setPx(img, 21, x, y, clampByte(96 + n), clampByte(98 + n), clampByte(104 + n));
            }
        }
    }
    // 22: REDSTONE (bright crimson circuit/block)
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            bool trace = (x == 7 || x == 8 || y == 7 || y == 8);
            int n = static_cast<int>(pixHash(x, y, 122) % 19) - 9;
            setPx(img, 22, x, y, clampByte((trace ? 255 : 204) + n), clampByte((trace ? 58 : 26) + n), clampByte((trace ? 42 : 24) + n));
        }
    }
    // 23: SEA LANTERN / GLOWSTONE (bright emissive aqua-white pillar like sugarcane farm!)
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            bool rim = (x <= 1 || x >= 14 || y <= 1 || y >= 14);
            if (rim) setPx(img, 23, x, y, 152, 208, 198);
            else setPx(img, 23, x, y, 228, 250, 246);
        }
    }
    // 24: IRON / QUARTZ / WHITE
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            bool rim = (x == 0 || y == 0 || x == 15 || y == 15);
            int base = rim ? 202 : 234;
            setPx(img, 24, x, y, base, base + 2, base + 5);
        }
    }
    // 25: GOLD / YELLOW
    fillNoiseTile(img, 25, 242, 206, 62, 12, 125);
    // 26: DIAMOND / LAPIS / PRISMARINE
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            bool gem = (pixHash(x, y, 126) % 7 == 0);
            if (gem) setPx(img, 26, x, y, 76, 234, 232);
            else setPx(img, 26, x, y, 52, 166, 178);
        }
    }
    // 27: EMERALD / LIME
    fillNoiseTile(img, 27, 56, 212, 92, 14, 127);
    // 28: ORE (stone with bright golden/cyan ore flecks)
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            int h = static_cast<int>(pixHash(x, y, 128) % 100);
            if (h < 16) setPx(img, 28, x, y, 248, 208, 86);
            else {
                int n = (h % 17) - 8;
                setPx(img, 28, x, y, clampByte(124 + n), clampByte(126 + n), clampByte(130 + n));
            }
        }
    }
    // 29: OBSIDIAN
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            bool sheen = (pixHash(x, y, 129) % 8 == 0);
            setPx(img, 29, x, y, sheen ? 68 : 26, sheen ? 42 : 18, sheen ? 104 : 42);
        }
    }
    // 30: BEDROCK
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            int h = static_cast<int>(pixHash(x, y, 130) % 3);
            uint8_t c = (h == 0) ? 36 : (h == 1 ? 74 : 114);
            setPx(img, 30, x, y, c, c, c);
        }
    }
    // 31: NETHERRACK
    fillNoiseTile(img, 31, 118, 48, 46, 16, 131);
    // 32: NETHER BRICKS
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            bool m = (y % 4 == 0 || ((x + (y / 4) * 4) % 8 == 0));
            setPx(img, 32, x, y, m ? 34 : 68, m ? 16 : 32, m ? 20 : 38);
        }
    }
    // 33: SOUL SAND
    fillNoiseTile(img, 33, 86, 66, 54, 14, 133);
    // 34: SHULKER / PURPLE
    fillNoiseTile(img, 34, 152, 86, 198, 12, 134);
    // 35: RED CONCRETE / TERRACOTTA
    fillNoiseTile(img, 35, 186, 58, 52, 10, 135);
    // 36: BLUE CONCRETE
    fillNoiseTile(img, 36, 56, 112, 198, 10, 136);
    // 37: ORANGE / COPPER
    fillNoiseTile(img, 37, 224, 126, 44, 12, 137);
    // 38: CHARCOAL / BLACK
    fillNoiseTile(img, 38, 42, 46, 54, 9, 138);
    // 39: SMOOTH STONE SLAB (clean light stone tile like villager pod roofs!)
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            bool rim = (x == 0 || y == 0 || x == 15 || y == 15);
            int base = rim ? 142 : 172;
            int n = static_cast<int>(pixHash(x, y, 139) % 9) - 4;
            setPx(img, 39, x, y, clampByte(base + n), clampByte(base + n), clampByte(base + n + 3));
        }
    }

    // 47: SCULK / DEEP DARK (deep teal obsidian with glowing cyan tendrils)
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            int h = static_cast<int>(pixHash(x, y, 147) % 100);
            if (h < 14) setPx(img, 47, x, y, 18, 210, 218);
            else if (h < 34) setPx(img, 47, x, y, 12, 84, 96);
            else setPx(img, 47, x, y, 8, 24, 34);
        }
    }
    // 48: AMETHYST / PURPUR (crystalline violet shimmer)
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            bool glint = ((x + y * 2) % 9 == 0);
            int n = static_cast<int>(pixHash(x, y, 148) % 19) - 9;
            setPx(img, 48, x, y, clampByte((glint ? 214 : 148) + n), clampByte((glint ? 156 : 96) + n), clampByte((glint ? 248 : 212) + n));
        }
    }
    // 49: MAGMA / CRIMSON NYLIUM (molten dark crimson)
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            int h = static_cast<int>(pixHash(x / 2, y / 2, 149) % 100);
            if (h < 22) setPx(img, 49, x, y, 242, 118, 30);
            else setPx(img, 49, x, y, 136, 30, 38);
        }
    }
    // 50: WARPED / PRISMARINE / OXIDIZED COPPER / CYAN
    fillNoiseTile(img, 50, 48, 156, 148, 15, 150);
    // 51: CHERRY / PINK / CORAL
    fillNoiseTile(img, 51, 232, 146, 174, 14, 151);
    // 52: BAMBOO / MOSS / CACTUS / MELON
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            bool rib = (x % 4 == 0);
            int n = static_cast<int>(pixHash(x, y, 152) % 15) - 7;
            setPx(img, 52, x, y, clampByte((rib ? 72 : 104) + n), clampByte((rib ? 132 : 168) + n), clampByte((rib ? 48 : 66) + n));
        }
    }
    // 53: DARK WOOD (Spruce / Dark Oak / Mangrove)
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            bool seam = (y % 4 == 0);
            int n = static_cast<int>(pixHash(x / 2, y, 153) % 13) - 6;
            setPx(img, 53, x, y, clampByte((seam ? 68 : 98) + n), clampByte((seam ? 46 : 66) + n), clampByte((seam ? 28 : 42) + n));
        }
    }
    // 54: LIGHT WOOD (Birch / Pale Oak)
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            bool seam = (y % 4 == 0);
            int n = static_cast<int>(pixHash(x / 2, y, 154) % 11) - 5;
            setPx(img, 54, x, y, clampByte((seam ? 176 : 208) + n), clampByte((seam ? 162 : 194) + n), clampByte((seam ? 124 : 154) + n));
        }
    }
    // 55: STAIRS (stepped bevel pattern)
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            bool stepLine = (y == 7 || y == 8);
            int base = (y < 8) ? 156 : 124;
            if (stepLine) base = 88;
            int n = static_cast<int>(pixHash(x, y, 155) % 11) - 5;
            setPx(img, 55, x, y, clampByte(base + n), clampByte(base - 8 + n), clampByte(base - 20 + n));
        }
    }
    // 56: CLAY BRICKS / TERRACOTTA
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            bool m = (y % 4 == 0 || ((x + (y / 4) * 4) % 8 == 0));
            int n = static_cast<int>(pixHash(x, y, 156) % 13) - 6;
            if (m) setPx(img, 56, x, y, 194, 186, 174);
            else setPx(img, 56, x, y, clampByte(162 + n), clampByte(88 + n), clampByte(68 + n));
        }
    }
    // 57: FENCES / WALLS / LADDERS / SCAFFOLDING
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            bool post = (x >= 5 && x <= 10);
            bool rail = (y == 4 || y == 5 || y == 11 || y == 12);
            int n = static_cast<int>(pixHash(x, y, 157) % 11) - 5;
            if (post || rail) setPx(img, 57, x, y, clampByte(158 + n), clampByte(124 + n), clampByte(82 + n));
            else setPx(img, 57, x, y, clampByte(112 + n), clampByte(88 + n), clampByte(58 + n));
        }
    }
    // 58: DOORS / TRAPDOORS / BEDS / SIGNS
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            bool frame = (x <= 1 || x >= 14 || y <= 1 || y >= 14 || y == 8);
            bool knob = (x == 12 && y == 9);
            if (knob) setPx(img, 58, x, y, 236, 204, 88);
            else if (frame) setPx(img, 58, x, y, 114, 78, 46);
            else setPx(img, 58, x, y, 168, 122, 74);
        }
    }
    // 59: CARPET / SNOW LAYER / COBWEB
    fillNoiseTile(img, 59, 236, 240, 246, 8, 159);
    // 60: END STONE / SANDSTONE / BONE
    fillNoiseTile(img, 60, 224, 218, 164, 14, 160);
    // 61: GRANITE / BROWN / MUSHROOM
    fillNoiseTile(img, 61, 146, 102, 84, 15, 161);
    // 62: END PORTAL FRAME / COMMAND / SPECIAL
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            bool eye = (x >= 5 && x <= 10 && y >= 5 && y <= 10);
            if (eye) setPx(img, 62, x, y, 42, 168, 142);
            else setPx(img, 62, x, y, 208, 204, 152);
        }
    }

    // --- Special Face Tiles (64..70) ---
    // 64: Grass Block Side (lush green top overhang + brown dirt below!)
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            int fringe = 3 + static_cast<int>(pixHash(x, 0, 140) % 3);
            int n = static_cast<int>(pixHash(x, y, 141) % 15) - 7;
            if (y < fringe) {
                setPx(img, 64, x, y, clampByte(106 + n), clampByte(168 + n), clampByte(62 + n));
            } else {
                setPx(img, 64, x, y, clampByte(134 + n), clampByte(96 + n), clampByte(67 + n));
            }
        }
    }
    // 65: Log Top (concentric rings)
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            int d = std::max(std::abs(x - 7), std::abs(y - 7));
            bool bark = (d >= 7);
            bool ring = (d == 2 || d == 5);
            if (bark) setPx(img, 65, x, y, 96, 72, 46);
            else if (ring) setPx(img, 65, x, y, 152, 118, 76);
            else setPx(img, 65, x, y, 186, 152, 102);
        }
    }
    // 66: Chest Top
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            bool rim = (x == 0 || x == 15 || y == 0 || y == 15);
            int n = static_cast<int>(pixHash(x, y, 142) % 11) - 5;
            if (rim) setPx(img, 66, x, y, 82, 56, 26);
            else setPx(img, 66, x, y, clampByte(184 + n), clampByte(132 + n), clampByte(52 + n));
        }
    }
    // 67: Piston Top (wooden pusher plate)
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            bool rim = (x == 0 || x == 15 || y == 0 || y == 15);
            int n = static_cast<int>(pixHash(x, y, 143) % 11) - 5;
            if (rim) setPx(img, 67, x, y, 134, 104, 62);
            else setPx(img, 67, x, y, clampByte(184 + n), clampByte(150 + n), clampByte(94 + n));
        }
    }
    // 68: Hopper Top (metallic rim + dark central funnel!)
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            bool outer = (x <= 1 || x >= 14 || y <= 1 || y >= 14);
            bool hole = (x >= 4 && x <= 11 && y >= 4 && y <= 11);
            if (outer) setPx(img, 68, x, y, 104, 106, 114);
            else if (hole) setPx(img, 68, x, y, 36, 38, 44);
            else setPx(img, 68, x, y, 72, 74, 80);
        }
    }
    // 69: Observer / Machine Top (arrow chevron)
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            bool arrow = (std::abs(x - 7) + (y / 2) == 6 || (x >= 6 && x <= 9 && y >= 7 && y <= 12));
            setPx(img, 69, x, y, arrow ? 148 : 88, arrow ? 152 : 90, arrow ? 158 : 96);
        }
    }
    // 70: Farmland Top (tilled rows)
    for (int y = 0; y < 16; ++y) {
        for (int x = 0; x < 16; ++x) {
            bool furrow = (y % 4 == 0);
            int n = static_cast<int>(pixHash(x, y, 146) % 11) - 5;
            setPx(img, 70, x, y, clampByte((furrow ? 64 : 104) + n), clampByte((furrow ? 42 : 70) + n), clampByte((furrow ? 28 : 46) + n));
        }
    }

    glGenTextures(1, &atlas_tex_);
    glBindTexture(GL_TEXTURE_2D, atlas_tex_);
    glTexImage2D(GL_TEXTURE_2D, 0, GL_RGBA, ATLAS_W, ATLAS_H, 0, GL_RGBA, GL_UNSIGNED_BYTE, img.data());
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_NEAREST);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_NEAREST);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
    glBindTexture(GL_TEXTURE_2D, 0);
}

void WorldRenderer3D::rebuildWorldMesh(const World3DSnapshot& snap) {
    std::vector<BlockVert> opaque;
    std::vector<BlockVert> trans;
    opaque.reserve(snap.voxels.size() * 12);
    trans.reserve(snap.voxels.size() * 3);

    for (const auto& v : snap.voxels) {
        if (v.matId == 0 || v.faceMask == 0) continue;
        bool isTr = isTranslucentMat(v.matId);
        float em = isEmissiveMat(v.matId) ? 1.0f : 0.0f;
        auto& dst = isTr ? trans : opaque;

        float bx = static_cast<float>(v.dx);
        float by = static_cast<float>(v.dy);
        float bz = static_cast<float>(v.dz);
        float sx = 1.0f, sy = 1.0f, sz = 1.0f;

        // Authentic Minecraft silhouette proportions for non-full blocks
        if (v.matId == 15 || v.matId == 17) {
            sy = ((v.faceMask & 1u) != 0) ? 0.88f : 1.0f;
        } else if (v.matId == 39) { // slabs
            sy = 0.52f;
        } else if (v.matId == 59) { // carpets / snow layer / cobweb
            sy = 0.14f;
        } else if (v.matId == 57) { // fences / walls / ladders
            bx += 0.24f; bz += 0.24f;
            sx = 0.52f; sy = 1.0f; sz = 0.52f;
        } else if (v.matId == 22) { // redstone / rails / repeaters
            sy = 0.18f;
        } else if (v.matId == 18) { // chest slightly inset
            bx += 0.06f; bz += 0.06f;
            sx = 0.88f; sy = 0.88f; sz = 0.88f;
        } else if (v.matId == 13) { // sugarcane/crops slim vertical stalks
            bx += 0.14f; bz += 0.14f;
            sx = 0.72f; sy = 0.96f; sz = 0.72f;
        }

        for (int f = 0; f < 6; ++f) {
            if ((v.faceMask & (1u << f)) == 0) continue;
            emitFaceQuad(dst, bx, by, bz, sx, sy, sz, f, tileForFace(v.matId, f), em);
        }
    }

    opaque_verts_ = static_cast<int>(opaque.size());
    trans_verts_ = static_cast<int>(trans.size());

    g_gl.BindBuffer(GL_ARRAY_BUFFER, opaque_vbo_);
    g_gl.BufferData(GL_ARRAY_BUFFER, static_cast<ptrdiff_t>(opaque.size() * sizeof(BlockVert)),
                    opaque.empty() ? nullptr : opaque.data(), GL_STATIC_DRAW);

    g_gl.BindBuffer(GL_ARRAY_BUFFER, trans_vbo_);
    g_gl.BufferData(GL_ARRAY_BUFFER, static_cast<ptrdiff_t>(trans.size() * sizeof(BlockVert)),
                    trans.empty() ? nullptr : trans.data(), GL_STATIC_DRAW);

    g_gl.BindBuffer(GL_ARRAY_BUFFER, 0);
    cached_version_ = snap.version;
}

void WorldRenderer3D::computeMatrices(
    const World3DCamera& cam,
    const World3DSnapshot& snap,
    int width, int height,
    float outMVP[16],
    float outRight[3],
    float outUp[3],
    float outFwd[3],
    float outCenter[3]
) const {
    float aspect = (height > 0) ? (static_cast<float>(width) / static_cast<float>(height)) : 1.0f;
    bool usePersp = (cam.perspective && !cam.topDown2D);
    float yawDeg = cam.topDown2D ? 0.0f : cam.yawDeg;
    float pitchDeg = cam.topDown2D ? 89.5f : (usePersp ? std::clamp(cam.pitchDeg, -85.0f, 85.0f) : std::clamp(cam.pitchDeg, 10.0f, 89.5f));
    float yaw = yawDeg * 3.14159265f / 180.0f;
    float pitch = pitchDeg * 3.14159265f / 180.0f;

    float cp = std::cos(pitch), sp = std::sin(pitch);
    float cy = std::cos(yaw), sy = std::sin(yaw);

    // Direction FROM target TO camera eye
    float eyeDir[3] = { sy * cp, sp, cy * cp };
    // Forward direction (FROM camera INTO scene)
    outFwd[0] = -eyeDir[0];
    outFwd[1] = -eyeDir[1];
    outFwd[2] = -eyeDir[2];

    // Right vector = normalize(cross(fwd, worldUp(0,1,0)))
    float rx = -outFwd[2];
    float ry = 0.0f;
    float rz = outFwd[0];
    float rlen = std::sqrt(rx * rx + rz * rz);
    if (rlen < 1e-5f) {
        rx = cy;
        rz = -sy;
        rlen = std::sqrt(rx * rx + rz * rz);
        if (rlen < 1e-5f) { rx = 1.0f; rz = 0.0f; rlen = 1.0f; }
    }
    outRight[0] = rx / rlen;
    outRight[1] = ry;
    outRight[2] = rz / rlen;

    // Up vector = cross(right, fwd)
    outUp[0] = outRight[1] * outFwd[2] - outRight[2] * outFwd[1];
    outUp[1] = outRight[2] * outFwd[0] - outRight[0] * outFwd[2];
    outUp[2] = outRight[0] * outFwd[1] - outRight[1] * outFwd[0];

    float cx = (cam.followBot ? snap.botX : 0.0f) + cam.panX;
    float cyPos = (cam.followBot ? snap.botY : 0.0f) + cam.panY + (usePersp ? 1.8f : 0.0f);
    float cz = (cam.followBot ? snap.botZ : 0.0f) + cam.panZ;
    outCenter[0] = cx;
    outCenter[1] = cyPos;
    outCenter[2] = cz;

    // Free 3D = true Minecraft Spectator Freecam (no orbit zoom! eye right at position, or fixed 7.5-block chase if Follow ON)
    float dist = usePersp ? (cam.followBot ? 7.5f : 0.0f) : 340.0f;
    float ex = cx + eyeDir[0] * dist;
    float ey = cyPos + eyeDir[1] * dist;
    float ez = cz + eyeDir[2] * dist;

    // Column-major View matrix
    float V[16] = {
        outRight[0], outUp[0], -outFwd[0], 0.0f,
        outRight[1], outUp[1], -outFwd[1], 0.0f,
        outRight[2], outUp[2], -outFwd[2], 0.0f,
        -(outRight[0] * ex + outRight[1] * ey + outRight[2] * ez),
        -(outUp[0] * ex + outUp[1] * ey + outUp[2] * ez),
        (outFwd[0] * ex + outFwd[1] * ey + outFwd[2] * ez),
        1.0f
    };

    float P[16] = {};
    if (usePersp) {
        float fovRad = 52.0f * 3.14159265f / 180.0f;
        float f = 1.0f / std::tan(fovRad * 0.5f);
        float zn = 0.5f;
        float zf = 820.0f;
        P[0] = f / aspect;
        P[5] = f;
        P[10] = (zf + zn) / (zn - zf);
        P[11] = -1.0f;
        P[14] = (2.0f * zf * zn) / (zn - zf);
    } else {
        float halfH = std::clamp(cam.zoom, 3.0f, 185.0f);
        float halfW = halfH * aspect;
        float zn = -520.0f;
        float zf = 960.0f;
        P[0] = 1.0f / halfW;
        P[5] = 1.0f / halfH;
        P[10] = -2.0f / (zf - zn);
        P[14] = -(zf + zn) / (zf - zn);
        P[15] = 1.0f;
    }

    mat4Mul(P, V, outMVP);
}

void WorldRenderer3D::syncSkinTextures(const World3DSnapshot& snap) {
    if (!gl_ok_) return;
    for (const auto& kv : snap.skins) {
        const std::string& key = kv.first;
        const auto& sp = kv.second;
        if (!sp || sp->width <= 0 || sp->height <= 0) continue;
        if (sp->rgba.size() < static_cast<size_t>(sp->width) * static_cast<size_t>(sp->height) * 4u) continue;

        auto& entry = skin_textures_[key];
        if (entry.glTex != 0 && entry.hash == sp->hash && entry.width == sp->width && entry.height == sp->height) {
            continue;
        }
        if (entry.glTex == 0) {
            glGenTextures(1, &entry.glTex);
        }
        glBindTexture(GL_TEXTURE_2D, entry.glTex);
        glTexImage2D(GL_TEXTURE_2D, 0, GL_RGBA, sp->width, sp->height, 0, GL_RGBA, GL_UNSIGNED_BYTE, sp->rgba.data());
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_NEAREST);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_NEAREST);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
        glBindTexture(GL_TEXTURE_2D, 0);
        entry.hash = sp->hash;
        entry.width = sp->width;
        entry.height = sp->height;
    }
}

bool WorldRenderer3D::getSkinTexture(const std::string& username, uint32_t& outTex, int& outW, int& outH) const {
    if (username.empty()) return false;
    auto it = skin_textures_.find(lowerSkinKey(username));
    if (it == skin_textures_.end() || it->second.glTex == 0) return false;
    outTex = it->second.glTex;
    outW = it->second.width;
    outH = it->second.height;
    return true;
}

uint32_t WorldRenderer3D::render(
    const World3DSnapshot& snap,
    const World3DCamera& cam,
    int width,
    int height,
    const World3DVoxelHit* hoverHit,
    bool hasSelection,
    int selMinX, int selMinY, int selMinZ,
    int selMaxX, int selMaxY, int selMaxZ,
    float accentR, float accentG, float accentB,
    const std::string& botUsername
) {
    if (!init() || !ensureFbo(width, height)) return 0;

    if (snap.valid) {
        if (snap.version != cached_version_) {
            rebuildWorldMesh(snap);
        }
        syncSkinTextures(snap);
    }

    // Save OpenGL state so ImGui is untouched
    GLint prevFbo = 0, prevProg = 0, prevVao = 0;
    GLint prevViewport[4] = {};
    glGetIntegerv(GL_FRAMEBUFFER_BINDING, &prevFbo);
    glGetIntegerv(GL_CURRENT_PROGRAM, &prevProg);
    glGetIntegerv(GL_VERTEX_ARRAY_BINDING, &prevVao);
    glGetIntegerv(GL_VIEWPORT, prevViewport);
    GLboolean prevScissor = glIsEnabled(GL_SCISSOR_TEST);
    GLboolean prevDepth = glIsEnabled(GL_DEPTH_TEST);
    GLboolean prevCull = glIsEnabled(GL_CULL_FACE);
    GLboolean prevBlend = glIsEnabled(GL_BLEND);

    g_gl.BindFramebuffer(GL_FRAMEBUFFER, fbo_);
    glViewport(0, 0, fbo_w_, fbo_h_);
    glDisable(GL_SCISSOR_TEST);

    // Sky / Dimension background color
    if (snap.dimension == 1) {
        glClearColor(0.11f, 0.05f, 0.06f, 1.0f); // Nether warm deep crimson-dark
    } else if (snap.dimension == 2) {
        glClearColor(0.06f, 0.05f, 0.11f, 1.0f); // End deep void
    } else {
        glClearColor(0.09f, 0.13f, 0.19f, 1.0f); // Overworld crisp twilight slate
    }
    glClear(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT);

    float mvp[16], right[3], up[3], fwd[3], center[3];
    computeMatrices(cam, snap, fbo_w_, fbo_h_, mvp, right, up, fwd, center);

    glEnable(GL_DEPTH_TEST);
    glDepthFunc(GL_LEQUAL);
    glDepthMask(GL_TRUE);
    // Backend already performs exact 6-neighbor face culling; disable backface culling so
    // overhangs, ceilings, bridges, and thin walls are NEVER see-through ("tembus")!
    glDisable(GL_CULL_FACE);
    glDisable(GL_BLEND);

    float ambR = 1.0f, ambG = 1.0f, ambB = 1.0f;
    if (snap.dimension == 1) { ambR = 1.05f; ambG = 0.88f; ambB = 0.84f; }

    float heightStrength = cam.topDown2D ? 1.0f : 0.45f;

    // 1) Opaque Minecraft blocks pass
    g_gl.UseProgram(block_prog_);
    g_gl.UniformMatrix4fv(g_gl.GetUniformLocation(block_prog_, "uMVP"), 1, GL_FALSE, mvp);
    g_gl.Uniform1i(g_gl.GetUniformLocation(block_prog_, "uAtlas"), 0);
    g_gl.Uniform3f(g_gl.GetUniformLocation(block_prog_, "uAmbient"), ambR, ambG, ambB);
    g_gl.Uniform1f(g_gl.GetUniformLocation(block_prog_, "uHeightStrength"), heightStrength);
    g_gl.ActiveTexture(GL_TEXTURE0);
    glBindTexture(GL_TEXTURE_2D, atlas_tex_);

    if (opaque_verts_ > 0) {
        g_gl.BindVertexArray(opaque_vao_);
        glDrawArrays(GL_TRIANGLES, 0, opaque_verts_);
    }

    // 2) Dynamic 3D entities (Skinned Bot & Player Avatars + fallback colored avatars + A* Path)
    std::vector<ColorVert> dynTris;
    std::vector<ColorVert> dynLines;
    dynTris.reserve(1024);
    dynLines.reserve(512);

    struct SkinnedDraw {
        uint32_t glTex;
        int width;
        int height;
        float x, y, z, yaw;
    };
    std::vector<SkinnedDraw> skinnedDraws;

    if (snap.valid) {
        // Bot avatar (use real-time Minecraft skin when available, else Factorio fallback!)
        uint32_t selfTex = 0; int selfW = 0, selfH = 0;
        if (!botUsername.empty() && getSkinTexture(botUsername, selfTex, selfW, selfH)) {
            skinnedDraws.push_back({ selfTex, selfW, selfH, snap.botX, snap.botY, snap.botZ, snap.yaw });
            emitFootRing(dynLines, snap.botX, snap.botY, snap.botZ, 0.56f, accentR, accentG, accentB, 0.95f);
        } else {
            emitPlayerAvatar(dynTris, snap.botX, snap.botY, snap.botZ, snap.yaw, 0.78f, 0.19f, 0.22f, true);
        }

        // Nearby players (real-time Minecraft skins!)
        for (const auto& pl : snap.players) {
            uint32_t pTex = 0; int pW = 0, pH = 0;
            if (getSkinTexture(pl.name, pTex, pW, pH)) {
                skinnedDraws.push_back({ pTex, pW, pH, pl.dx, pl.dy, pl.dz, pl.yaw });
                if (pl.trusted) emitFootRing(dynLines, pl.dx, pl.dy, pl.dz, 0.50f, 0.10f, 0.85f, 0.52f, 0.90f);
                else emitFootRing(dynLines, pl.dx, pl.dy, pl.dz, 0.50f, 0.95f, 0.30f, 0.30f, 0.90f);
            } else {
                if (pl.trusted) emitPlayerAvatar(dynTris, pl.dx, pl.dy, pl.dz, pl.yaw, 0.10f, 0.72f, 0.48f, false);
                else emitPlayerAvatar(dynTris, pl.dx, pl.dy, pl.dz, pl.yaw, 0.92f, 0.24f, 0.24f, false);
            }
        }

        // A* walk path ribbon in 3D!
        if (snap.path.size() >= 2) {
            for (size_t i = 0; i + 1 < snap.path.size(); ++i) {
                const auto& a = snap.path[i];
                const auto& b = snap.path[i + 1];
                dynLines.push_back({ a.x, a.y + 0.18f, a.z, accentR, accentG, accentB, 0.95f });
                dynLines.push_back({ b.x, b.y + 0.18f, b.z, accentR, accentG, accentB, 0.95f });
                emitColoredBox(dynTris, a.x, a.y + 0.12f, a.z, 0.12f, 0.06f, 0.12f, 0.0f, accentR, accentG, accentB, 0.9f);
            }
            const auto& last = snap.path.back();
            emitColoredBox(dynTris, last.x, last.y + 0.25f, last.z, 0.22f, 0.22f, 0.22f, 0.0f, accentR, accentG, accentB, 0.95f);
        }
    }

    // Optional chunk/ground reference grid (supports full R=160)
    if (cam.showGrid || !snap.valid || snap.voxels.empty()) {
        int rad = snap.valid ? std::min(snap.radius, 160) : 32;
        int step = (rad > 64) ? 16 : 4;
        float gy = 0.02f;
        for (int i = -rad; i <= rad; i += step) {
            bool major = (i % 16 == 0);
            float a = major ? 0.28f : 0.10f;
            dynLines.push_back({ static_cast<float>(i), gy, static_cast<float>(-rad), 0.75f, 0.85f, 1.0f, a });
            dynLines.push_back({ static_cast<float>(i), gy, static_cast<float>(rad), 0.75f, 0.85f, 1.0f, a });
            dynLines.push_back({ static_cast<float>(-rad), gy, static_cast<float>(i), 0.75f, 0.85f, 1.0f, a });
            dynLines.push_back({ static_cast<float>(rad), gy, static_cast<float>(i), 0.75f, 0.85f, 1.0f, a });
        }
    }

    if (!skinnedDraws.empty()) {
        glEnable(GL_BLEND);
        glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
        glDepthMask(GL_TRUE);
        glDisable(GL_CULL_FACE);

        g_gl.UseProgram(block_prog_);
        g_gl.UniformMatrix4fv(g_gl.GetUniformLocation(block_prog_, "uMVP"), 1, GL_FALSE, mvp);
        g_gl.Uniform1i(g_gl.GetUniformLocation(block_prog_, "uAtlas"), 0);
        g_gl.Uniform3f(g_gl.GetUniformLocation(block_prog_, "uAmbient"), 1.0f, 1.0f, 1.0f);
        g_gl.Uniform1f(g_gl.GetUniformLocation(block_prog_, "uHeightStrength"), 0.0f);
        g_gl.ActiveTexture(GL_TEXTURE0);
        g_gl.BindVertexArray(skin_vao_);
        g_gl.BindBuffer(GL_ARRAY_BUFFER, skin_vbo_);

        std::vector<BlockVert> skinMesh;
        skinMesh.reserve(432);
        for (const auto& sd : skinnedDraws) {
            skinMesh.clear();
            emitSkinnedPlayerAvatar(skinMesh, sd.x, sd.y, sd.z, sd.yaw, sd.width, sd.height);
            glBindTexture(GL_TEXTURE_2D, sd.glTex);
            g_gl.BufferData(GL_ARRAY_BUFFER, static_cast<ptrdiff_t>(skinMesh.size() * sizeof(BlockVert)),
                            skinMesh.data(), GL_DYNAMIC_DRAW);
            glDrawArrays(GL_TRIANGLES, 0, static_cast<GLsizei>(skinMesh.size()));
        }
        glDisable(GL_BLEND);
    }

    if (!dynTris.empty()) {
        g_gl.UseProgram(color_prog_);
        g_gl.UniformMatrix4fv(g_gl.GetUniformLocation(color_prog_, "uMVP"), 1, GL_FALSE, mvp);
        g_gl.BindVertexArray(dyn_vao_);
        g_gl.BindBuffer(GL_ARRAY_BUFFER, dyn_vbo_);
        g_gl.BufferData(GL_ARRAY_BUFFER, static_cast<ptrdiff_t>(dynTris.size() * sizeof(ColorVert)), dynTris.data(), GL_DYNAMIC_DRAW);
        glDrawArrays(GL_TRIANGLES, 0, static_cast<GLsizei>(dynTris.size()));
    }

    // 3) Translucent blocks pass (glass, water, ice) — see right into farms!
    if (trans_verts_ > 0) {
        glEnable(GL_BLEND);
        glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
        glDepthMask(GL_FALSE);
        glDisable(GL_CULL_FACE);

        g_gl.UseProgram(block_prog_);
        g_gl.UniformMatrix4fv(g_gl.GetUniformLocation(block_prog_, "uMVP"), 1, GL_FALSE, mvp);
        g_gl.Uniform1i(g_gl.GetUniformLocation(block_prog_, "uAtlas"), 0);
        g_gl.Uniform3f(g_gl.GetUniformLocation(block_prog_, "uAmbient"), ambR, ambG, ambB);
        g_gl.Uniform1f(g_gl.GetUniformLocation(block_prog_, "uHeightStrength"), heightStrength);
        g_gl.ActiveTexture(GL_TEXTURE0);
        glBindTexture(GL_TEXTURE_2D, atlas_tex_);
        g_gl.BindVertexArray(trans_vao_);
        glDrawArrays(GL_TRIANGLES, 0, trans_verts_);
    }

    // 4) Factorio-style Hover Wireframe & Yellow 3D Selection Box overlay!
    std::vector<ColorVert> selTris;
    if (hoverHit && hoverHit->hit) {
        float x0 = static_cast<float>(hoverHit->dx) - 0.02f;
        float y0 = static_cast<float>(hoverHit->dy) - 0.02f;
        float z0 = static_cast<float>(hoverHit->dz) - 0.02f;
        emitWireBox(dynLines, x0, y0, z0, x0 + 1.04f, y0 + 1.04f, z0 + 1.04f, 1.0f, 0.90f, 0.24f, 0.96f);
    }
    if (hasSelection) {
        float x0 = static_cast<float>(selMinX) - 0.03f;
        float y0 = static_cast<float>(selMinY) - 0.03f;
        float z0 = static_cast<float>(selMinZ) - 0.03f;
        float x1 = static_cast<float>(selMaxX + 1) + 0.03f;
        float y1 = static_cast<float>(selMaxY + 1) + 0.03f;
        float z1 = static_cast<float>(selMaxZ + 1) + 0.03f;
        emitWireBox(dynLines, x0, y0, z0, x1, y1, z1, 1.0f, 0.86f, 0.16f, 1.0f);
        emitColoredBox(selTris, (x0 + x1) * 0.5f, (y0 + y1) * 0.5f, (z0 + z1) * 0.5f,
                       (x1 - x0) * 0.5f, (y1 - y0) * 0.5f, (z1 - z0) * 0.5f,
                       0.0f, 1.0f, 0.86f, 0.16f, 0.18f);
    }

    glEnable(GL_BLEND);
    glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
    glDepthMask(GL_FALSE);
    glDisable(GL_CULL_FACE);

    if (!selTris.empty()) {
        g_gl.UseProgram(color_prog_);
        g_gl.UniformMatrix4fv(g_gl.GetUniformLocation(color_prog_, "uMVP"), 1, GL_FALSE, mvp);
        g_gl.BindVertexArray(dyn_vao_);
        g_gl.BindBuffer(GL_ARRAY_BUFFER, dyn_vbo_);
        g_gl.BufferData(GL_ARRAY_BUFFER, static_cast<ptrdiff_t>(selTris.size() * sizeof(ColorVert)), selTris.data(), GL_DYNAMIC_DRAW);
        glDrawArrays(GL_TRIANGLES, 0, static_cast<GLsizei>(selTris.size()));
    }

    if (!dynLines.empty()) {
        glLineWidth(2.0f);
        g_gl.UseProgram(color_prog_);
        g_gl.UniformMatrix4fv(g_gl.GetUniformLocation(color_prog_, "uMVP"), 1, GL_FALSE, mvp);
        g_gl.BindVertexArray(line_vao_);
        g_gl.BindBuffer(GL_ARRAY_BUFFER, line_vbo_);
        g_gl.BufferData(GL_ARRAY_BUFFER, static_cast<ptrdiff_t>(dynLines.size() * sizeof(ColorVert)), dynLines.data(), GL_DYNAMIC_DRAW);
        glDrawArrays(GL_LINES, 0, static_cast<GLsizei>(dynLines.size()));
        glLineWidth(1.0f);
    }

    // Restore OpenGL state cleanly
    glDepthMask(GL_TRUE);
    if (prevScissor) glEnable(GL_SCISSOR_TEST); else glDisable(GL_SCISSOR_TEST);
    if (prevDepth) glEnable(GL_DEPTH_TEST); else glDisable(GL_DEPTH_TEST);
    if (prevCull) glEnable(GL_CULL_FACE); else glDisable(GL_CULL_FACE);
    if (prevBlend) glEnable(GL_BLEND); else glDisable(GL_BLEND);
    g_gl.BindVertexArray(static_cast<GLuint>(prevVao));
    g_gl.UseProgram(static_cast<GLuint>(prevProg));
    g_gl.BindFramebuffer(GL_FRAMEBUFFER, static_cast<GLuint>(prevFbo));
    glViewport(prevViewport[0], prevViewport[1], prevViewport[2], prevViewport[3]);

    return color_tex_;
}

bool WorldRenderer3D::projectToScreen(
    const World3DCamera& cam,
    const World3DSnapshot& snap,
    float wx, float wy, float wz,
    ImVec2 canvasPos, ImVec2 canvasSize,
    ImVec2& outScreen
) const {
    if (canvasSize.x < 2.0f || canvasSize.y < 2.0f) return false;
    float mvp[16], right[3], up[3], fwd[3], center[3];
    computeMatrices(cam, snap, static_cast<int>(canvasSize.x), static_cast<int>(canvasSize.y), mvp, right, up, fwd, center);

    float cx = mvp[0] * wx + mvp[4] * wy + mvp[8] * wz + mvp[12];
    float cy = mvp[1] * wx + mvp[5] * wy + mvp[9] * wz + mvp[13];
    float cz = mvp[2] * wx + mvp[6] * wy + mvp[10] * wz + mvp[14];
    float cw = mvp[3] * wx + mvp[7] * wy + mvp[11] * wz + mvp[15];
    if (std::fabs(cw) < 1e-6f) return false;
    float nx = cx / cw;
    float ny = cy / cw;
    float nz = cz / cw;
    if (nz < -1.0f || nz > 1.0f) return false;

    outScreen.x = canvasPos.x + (nx * 0.5f + 0.5f) * canvasSize.x;
    outScreen.y = canvasPos.y + (0.5f - ny * 0.5f) * canvasSize.y;
    return (outScreen.x >= canvasPos.x - 40 && outScreen.x <= canvasPos.x + canvasSize.x + 40 &&
            outScreen.y >= canvasPos.y - 40 && outScreen.y <= canvasPos.y + canvasSize.y + 40);
}

World3DVoxelHit WorldRenderer3D::raycast(
    const World3DCamera& cam,
    const World3DSnapshot& snap,
    ImVec2 mousePos,
    ImVec2 canvasPos, ImVec2 canvasSize
) const {
    World3DVoxelHit best;
    if (!snap.valid || snap.voxels.empty() || canvasSize.x < 2.0f || canvasSize.y < 2.0f) return best;

    float mvp[16], right[3], up[3], fwd[3], center[3];
    computeMatrices(cam, snap, static_cast<int>(canvasSize.x), static_cast<int>(canvasSize.y), mvp, right, up, fwd, center);

    float aspect = canvasSize.x / canvasSize.y;
    float nx = ((mousePos.x - canvasPos.x) / canvasSize.x) * 2.0f - 1.0f;
    float ny = 1.0f - ((mousePos.y - canvasPos.y) / canvasSize.y) * 2.0f;

    float ox = 0.0f, oy = 0.0f, oz = 0.0f;
    float rdx = fwd[0], rdy = fwd[1], rdz = fwd[2];
    if (cam.perspective && !cam.topDown2D) {
        float dist = cam.followBot ? 7.5f : 0.0f;
        ox = center[0] - fwd[0] * dist;
        oy = center[1] - fwd[1] * dist;
        oz = center[2] - fwd[2] * dist;
        float tanHalf = std::tan(52.0f * 0.5f * 3.14159265f / 180.0f);
        float rx = nx * aspect * tanHalf;
        float ry = ny * tanHalf;
        rdx = fwd[0] + right[0] * rx + up[0] * ry;
        rdy = fwd[1] + right[1] * rx + up[1] * ry;
        rdz = fwd[2] + right[2] * rx + up[2] * ry;
        float rlen = std::sqrt(rdx * rdx + rdy * rdy + rdz * rdz);
        if (rlen > 1e-6f) { rdx /= rlen; rdy /= rlen; rdz /= rlen; }
    } else {
        float halfH = std::clamp(cam.zoom, 3.0f, 185.0f);
        float halfW = halfH * aspect;
        ox = center[0] - fwd[0] * 340.0f + right[0] * (nx * halfW) + up[0] * (ny * halfH);
        oy = center[1] - fwd[1] * 340.0f + right[1] * (nx * halfW) + up[1] * (ny * halfH);
        oz = center[2] - fwd[2] * 340.0f + right[2] * (nx * halfW) + up[2] * (ny * halfH);
    }

    float invDx = (std::fabs(rdx) > 1e-6f) ? (1.0f / rdx) : 1e9f;
    float invDy = (std::fabs(rdy) > 1e-6f) ? (1.0f / rdy) : 1e9f;
    float invDz = (std::fabs(rdz) > 1e-6f) ? (1.0f / rdz) : 1e9f;

    for (const auto& v : snap.voxels) {
        if (v.matId == 0) continue;
        float minX = static_cast<float>(v.dx);
        float minY = static_cast<float>(v.dy);
        float minZ = static_cast<float>(v.dz);

        float t1 = (minX - ox) * invDx;
        float t2 = (minX + 1.0f - ox) * invDx;
        float tmin = std::min(t1, t2);
        float tmax = std::max(t1, t2);

        float t3 = (minY - oy) * invDy;
        float t4 = (minY + 1.0f - oy) * invDy;
        tmin = std::max(tmin, std::min(t3, t4));
        tmax = std::min(tmax, std::max(t3, t4));

        float t5 = (minZ - oz) * invDz;
        float t6 = (minZ + 1.0f - oz) * invDz;
        tmin = std::max(tmin, std::min(t5, t6));
        tmax = std::min(tmax, std::max(t5, t6));

        if (tmax >= std::max(0.0f, tmin) && tmin < best.t) {
            best.hit = true;
            best.dx = v.dx;
            best.dy = v.dy;
            best.dz = v.dz;
            best.matId = v.matId;
            best.t = tmin;
        }
    }
    return best;
}

bool WorldRenderer3D::raycastGroundPlane(
    const World3DCamera& cam,
    const World3DSnapshot& snap,
    ImVec2 mousePos,
    ImVec2 canvasPos, ImVec2 canvasSize,
    float planeY,
    float& outX, float& outZ
) const {
    if (canvasSize.x < 2.0f || canvasSize.y < 2.0f) return false;
    float mvp[16], right[3], up[3], fwd[3], center[3];
    computeMatrices(cam, snap, static_cast<int>(canvasSize.x), static_cast<int>(canvasSize.y), mvp, right, up, fwd, center);

    float aspect = canvasSize.x / canvasSize.y;
    float nx = ((mousePos.x - canvasPos.x) / canvasSize.x) * 2.0f - 1.0f;
    float ny = 1.0f - ((mousePos.y - canvasPos.y) / canvasSize.y) * 2.0f;

    float ox = 0.0f, oy = 0.0f, oz = 0.0f;
    float rdx = fwd[0], rdy = fwd[1], rdz = fwd[2];
    if (cam.perspective && !cam.topDown2D) {
        float dist = cam.followBot ? 7.5f : 0.0f;
        ox = center[0] - fwd[0] * dist;
        oy = center[1] - fwd[1] * dist;
        oz = center[2] - fwd[2] * dist;
        float tanHalf = std::tan(52.0f * 0.5f * 3.14159265f / 180.0f);
        float rx = nx * aspect * tanHalf;
        float ry = ny * tanHalf;
        rdx = fwd[0] + right[0] * rx + up[0] * ry;
        rdy = fwd[1] + right[1] * rx + up[1] * ry;
        rdz = fwd[2] + right[2] * rx + up[2] * ry;
    } else {
        float halfH = std::clamp(cam.zoom, 3.0f, 185.0f);
        float halfW = halfH * aspect;
        ox = center[0] - fwd[0] * 340.0f + right[0] * (nx * halfW) + up[0] * (ny * halfH);
        oy = center[1] - fwd[1] * 340.0f + right[1] * (nx * halfW) + up[1] * (ny * halfH);
        oz = center[2] - fwd[2] * 340.0f + right[2] * (nx * halfW) + up[2] * (ny * halfH);
    }

    if (std::fabs(rdy) < 1e-4f) return false;
    float t = (planeY - oy) / rdy;
    outX = ox + rdx * t;
    outZ = oz + rdz * t;
    return true;
}

const char* WorldRenderer3D::materialName(uint8_t matId) {
    static const char* names[64] = {
        "Air", "Grass Block", "Dirt / Path", "Farmland / Mud", "Stone",
        "Cobblestone", "Stone Bricks", "Deepslate / Blackstone", "Sand", "Gravel / Tuff",
        "Wood Planks", "Wood Log", "Leaves", "Crops / Flora", "Glass / Pane",
        "Water", "Ice", "Lava / Fire", "Chest / Container", "Hopper / Fixture",
        "Piston", "Machine / Furnace", "Redstone / Rail", "Light / Lantern", "Iron / Quartz",
        "Gold / Yellow", "Diamond / Lapis", "Emerald / Green", "Ore", "Obsidian / Portal",
        "Bedrock / Netherite", "Netherrack", "Nether Bricks", "Soul Sand", "Shulker / Purple",
        "Red Block", "Blue Block", "Orange / Copper", "Dark Concrete", "Slab",
        "Block", "Block", "Block", "Block", "Block",
        "Block", "Block", "Sculk", "Amethyst / Purpur", "Magma / Crimson",
        "Warped / Prismarine", "Cherry / Pink", "Bamboo / Moss", "Dark Wood", "Birch / Pale Wood",
        "Stairs", "Bricks / Terracotta", "Fence / Wall", "Door / Bed / Sign", "Carpet / Snow",
        "End Stone / Sandstone", "Granite / Brown", "Portal Frame / Special", "Block"
    };
    return (matId < 64) ? names[matId] : "Block";
}
