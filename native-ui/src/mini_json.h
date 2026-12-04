#pragma once

#include <cctype>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <map>
#include <string>
#include <vector>

namespace mini_json {

enum class Type { Null, Bool, Number, String, Array, Object };

struct Value {
    Type type = Type::Null;
    bool bval = false;
    double nval = 0.0;
    std::string sval;
    std::vector<Value> arr;
    std::map<std::string, Value> obj;

    bool is_null() const { return type == Type::Null; }
    bool is_bool() const { return type == Type::Bool; }
    bool is_number() const { return type == Type::Number; }
    bool is_string() const { return type == Type::String; }
    bool is_array() const { return type == Type::Array; }
    bool is_object() const { return type == Type::Object; }

    bool as_bool(bool def = false) const { return type == Type::Bool ? bval : def; }
    double as_double(double def = 0.0) const { return type == Type::Number ? nval : def; }
    int as_int(int def = 0) const { return type == Type::Number ? static_cast<int>(nval) : def; }
    int64_t as_i64(int64_t def = 0) const { return type == Type::Number ? static_cast<int64_t>(nval) : def; }
    std::string as_str(const std::string& def = "") const { return type == Type::String ? sval : def; }

    const Value& get(const std::string& key) const {
        static const Value kNull;
        if (type != Type::Object) return kNull;
        auto it = obj.find(key);
        return it != obj.end() ? it->second : kNull;
    }

    static Value make_obj() { Value v; v.type = Type::Object; return v; }
    static Value make_arr() { Value v; v.type = Type::Array; return v; }
    static Value make_str(const std::string& s) { Value v; v.type = Type::String; v.sval = s; return v; }
    static Value make_num(double n) { Value v; v.type = Type::Number; v.nval = n; return v; }
    static Value make_bool(bool b) { Value v; v.type = Type::Bool; v.bval = b; return v; }
    static Value make_null() { return Value{}; }
};

inline std::string escape_str(const std::string& s) {
    std::string out = "\"";
    out.reserve(s.size() + 4);
    for (unsigned char c : s) {
        switch (c) {
            case '"': out += "\\\""; break;
            case '\\': out += "\\\\"; break;
            case '\b': out += "\\b"; break;
            case '\f': out += "\\f"; break;
            case '\n': out += "\\n"; break;
            case '\r': out += "\\r"; break;
            case '\t': out += "\\t"; break;
            default:
                if (c < 0x20) {
                    char buf[8];
                    std::snprintf(buf, sizeof(buf), "\\u%04x", c);
                    out += buf;
                } else {
                    out += static_cast<char>(c);
                }
                break;
        }
    }
    out += '"';
    return out;
}

inline std::string dump(const Value& v) {
    switch (v.type) {
        case Type::Null: return "null";
        case Type::Bool: return v.bval ? "true" : "false";
        case Type::Number: {
            char buf[64];
            if (v.nval == static_cast<double>(static_cast<int64_t>(v.nval))) {
                std::snprintf(buf, sizeof(buf), "%lld", static_cast<long long>(static_cast<int64_t>(v.nval)));
            } else {
                std::snprintf(buf, sizeof(buf), "%.6g", v.nval);
            }
            return buf;
        }
        case Type::String: return escape_str(v.sval);
        case Type::Array: {
            std::string out = "[";
            for (size_t i = 0; i < v.arr.size(); ++i) {
                if (i > 0) out += ',';
                out += dump(v.arr[i]);
            }
            out += ']';
            return out;
        }
        case Type::Object: {
            std::string out = "{";
            bool first = true;
            for (const auto& kv : v.obj) {
                if (!first) out += ',';
                first = false;
                out += escape_str(kv.first);
                out += ':';
                out += dump(kv.second);
            }
            out += '}';
            return out;
        }
    }
    return "null";
}

class Parser {
public:
    explicit Parser(const std::string& src) : s_(src), i_(0) {}

    bool parse(Value& out) {
        skip_ws();
        if (!parse_value(out)) return false;
        skip_ws();
        return true;
    }

private:
    const std::string& s_;
    size_t i_;

    void skip_ws() {
        while (i_ < s_.size() && (s_[i_] == ' ' || s_[i_] == '\t' || s_[i_] == '\r' || s_[i_] == '\n')) ++i_;
    }

    bool parse_value(Value& out) {
        skip_ws();
        if (i_ >= s_.size()) return false;
        char c = s_[i_];
        if (c == '{') return parse_obj(out);
        if (c == '[') return parse_arr(out);
        if (c == '"') {
            std::string str;
            if (!parse_string(str)) return false;
            out = Value::make_str(str);
            return true;
        }
        if (c == 't' && s_.compare(i_, 4, "true") == 0) { i_ += 4; out = Value::make_bool(true); return true; }
        if (c == 'f' && s_.compare(i_, 5, "false") == 0) { i_ += 5; out = Value::make_bool(false); return true; }
        if (c == 'n' && s_.compare(i_, 4, "null") == 0) { i_ += 4; out = Value::make_null(); return true; }
        if (c == '-' || std::isdigit(static_cast<unsigned char>(c))) return parse_num(out);
        return false;
    }

    bool parse_string(std::string& out) {
        if (i_ >= s_.size() || s_[i_] != '"') return false;
        ++i_;
        out.clear();
        while (i_ < s_.size()) {
            char c = s_[i_++];
            if (c == '"') return true;
            if (c == '\\') {
                if (i_ >= s_.size()) return false;
                char e = s_[i_++];
                switch (e) {
                    case '"': out += '"'; break;
                    case '\\': out += '\\'; break;
                    case '/': out += '/'; break;
                    case 'b': out += '\b'; break;
                    case 'f': out += '\f'; break;
                    case 'n': out += '\n'; break;
                    case 'r': out += '\r'; break;
                    case 't': out += '\t'; break;
                    case 'u': {
                        if (i_ + 4 > s_.size()) return false;
                        unsigned int cp = 0;
                        for (int k = 0; k < 4; ++k) {
                            char h = s_[i_++];
                            cp <<= 4;
                            if (h >= '0' && h <= '9') cp |= (h - '0');
                            else if (h >= 'a' && h <= 'f') cp |= (h - 'a' + 10);
                            else if (h >= 'A' && h <= 'F') cp |= (h - 'A' + 10);
                        }
                        if (cp < 0x80) {
                            out += static_cast<char>(cp);
                        } else if (cp < 0x800) {
                            out += static_cast<char>(0xC0 | (cp >> 6));
                            out += static_cast<char>(0x80 | (cp & 0x3F));
                        } else {
                            out += static_cast<char>(0xE0 | (cp >> 12));
                            out += static_cast<char>(0x80 | ((cp >> 6) & 0x3F));
                            out += static_cast<char>(0x80 | (cp & 0x3F));
                        }
                        break;
                    }
                    default: out += e; break;
                }
            } else {
                out += c;
            }
        }
        return false;
    }

    bool parse_num(Value& out) {
        size_t start = i_;
        if (s_[i_] == '-') ++i_;
        while (i_ < s_.size() && std::isdigit(static_cast<unsigned char>(s_[i_]))) ++i_;
        if (i_ < s_.size() && s_[i_] == '.') {
            ++i_;
            while (i_ < s_.size() && std::isdigit(static_cast<unsigned char>(s_[i_]))) ++i_;
        }
        if (i_ < s_.size() && (s_[i_] == 'e' || s_[i_] == 'E')) {
            ++i_;
            if (i_ < s_.size() && (s_[i_] == '+' || s_[i_] == '-')) ++i_;
            while (i_ < s_.size() && std::isdigit(static_cast<unsigned char>(s_[i_]))) ++i_;
        }
        char* endp = nullptr;
        double d = std::strtod(s_.c_str() + start, &endp);
        out = Value::make_num(d);
        return true;
    }

    bool parse_arr(Value& out) {
        out = Value::make_arr();
        ++i_;
        skip_ws();
        if (i_ < s_.size() && s_[i_] == ']') { ++i_; return true; }
        while (i_ < s_.size()) {
            Value elem;
            if (!parse_value(elem)) return false;
            out.arr.push_back(std::move(elem));
            skip_ws();
            if (i_ < s_.size() && s_[i_] == ',') { ++i_; continue; }
            if (i_ < s_.size() && s_[i_] == ']') { ++i_; return true; }
            return false;
        }
        return false;
    }

    bool parse_obj(Value& out) {
        out = Value::make_obj();
        ++i_;
        skip_ws();
        if (i_ < s_.size() && s_[i_] == '}') { ++i_; return true; }
        while (i_ < s_.size()) {
            skip_ws();
            std::string key;
            if (!parse_string(key)) return false;
            skip_ws();
            if (i_ >= s_.size() || s_[i_] != ':') return false;
            ++i_;
            Value val;
            if (!parse_value(val)) return false;
            out.obj[std::move(key)] = std::move(val);
            skip_ws();
            if (i_ < s_.size() && s_[i_] == ',') { ++i_; continue; }
            if (i_ < s_.size() && s_[i_] == '}') { ++i_; return true; }
            return false;
        }
        return false;
    }
};

inline bool parse(const std::string& src, Value& out) {
    Parser p(src);
    return p.parse(out);
}

} // namespace mini_json
