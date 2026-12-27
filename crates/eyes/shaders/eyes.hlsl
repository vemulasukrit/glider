// What the graphics card does for the eyes. Every pass draws one triangle that covers its
// whole target, so each pixel shader only answers: what belongs in this pixel?

cbuffer Numbers : register(b0)
{
    int2 from;      // added to a target pixel to get a source pixel
    int2 last;      // the last source pixel, bottom right
    float2 start;   // shrinking: where the first target pixel begins in the source
    float2 stride;  // shrinking: how many source pixels go into one target pixel
    uint turn;      // how a screen's image lies in memory, in quarter turns
};

Texture2D<float4> source : register(t0);
Texture2D<float4> newer  : register(t1);

float4 cover(uint n : SV_VertexID) : SV_Position
{
    float2 corner = float2(n << 1 & 2, n & 2);
    return float4(corner.x * 2 - 1, 1 - corner.y * 2, 0, 1);
}

// Windows shares the image of a turned screen unturned. This finds an upright pixel in it.
int2 turned(int2 p)
{
    switch (turn)
    {
        case 1:  return int2(p.y, last.x - p.x);
        case 2:  return last - p;
        case 3:  return int2(last.y - p.y, p.x);
        default: return p;
    }
}

// Copies pixels one to one. Outside the source the nearest edge pixel repeats.
float4 place(float4 at : SV_Position) : SV_Target
{
    int2 p = clamp(int2(at.xy) + from, 0, last);
    return float4(source.Load(int3(turned(p), 0)).rgb, 1);
}

// Catmull-Rom, stretched over all source pixels that end up in a target pixel. It keeps the
// thin strokes of small letters, where plain averaging makes them pale.
float weight(float x)
{
    x = abs(x);
    if (x < 1) return (1.5 * x - 2.5) * x * x + 1;
    if (x < 2) return ((2.5 - 0.5 * x) * x - 4) * x + 2;
    return 0;
}

float4 shrink(float middle, float wide, int end, int2 along, int2 across)
{
    float4 sum = 0;
    int stop = (int)floor(middle + 2 * wide);
    [loop] for (int i = (int)floor(middle - 2 * wide); i <= stop; i++)
    {
        float w = weight((i + 0.5 - middle) / wide);
        sum += w * float4(source.Load(int3(along * clamp(i, 0, end) + across, 0)).rgb, 1);
    }
    return float4(sum.rgb / sum.a, 1);
}

float4 shrink_x(float4 at : SV_Position) : SV_Target
{
    return shrink(start.x + at.x * stride.x, stride.x, last.x, int2(1, 0), int2(0, at.y));
}

float4 shrink_y(float4 at : SV_Position) : SV_Target
{
    return shrink(start.y + at.y * stride.y, stride.y, last.y, int2(0, 1), int2(at.x, 0));
}

// Each target pixel stands for a cell of 16 x 16 screen pixels and says which box inside it
// really changed. Programs often redraw things without changing them, and Windows reports
// that as a change.
uint compare(float4 at : SV_Position) : SV_Target
{
    int2 corner = int2(at.xy) * 16;
    int2 low = 16, high = -1;
    [loop] for (int y = 0; y < 16; y++)
    {
        [loop] for (int x = 0; x < 16; x++)
        {
            int2 p = corner + int2(x, y);
            // Past the edge there may be leftovers of an earlier, larger image.
            if (all(p <= last) && any(source.Load(int3(p, 0)).rgb != newer.Load(int3(turned(p), 0)).rgb))
            {
                low = min(low, int2(x, y));
                high = max(high, int2(x, y));
            }
        }
    }
    return high.x < 0 ? 0 : 1u << 31 | low.x | low.y << 4 | high.x << 8 | high.y << 12;
}
