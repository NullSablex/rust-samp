// Fixture for the rust-samp SDK tests: every public records what it
// received in a global, which the tests then read back.
#pragma semicolon 1

native Test_Echo(value);
native Test_Concat(dest[], size, const left[], const right[]);
native Test_Capture(const format[], {Float, _}:...);
native Test_SetRef(&value);
// Hands the tests the addresses of the global arrays, which Pawn cannot
// make public.
native Test_Expose(str[], arr[], packed[], out[]);

public g_Int;
public Float:g_Float;
new g_Str[32];
new g_Array[4];
public g_Calls;
new g_Packed[16 char];
new g_Out[32];

forward OnArgs(i, Float:f, const s[], const a[]);
forward OnNothing();
forward CallEcho(v);
forward CallConcat();
forward CallCapture();
forward CallSetRef();
forward FillPacked();
forward Expose();

main() {}

public Expose() {
    return Test_Expose(g_Str, g_Array, g_Packed, g_Out);
}

public OnArgs(i, Float:f, const s[], const a[]) {
    g_Int = i;
    g_Float = f;
    strcopy(g_Str, s);
    for (new k = 0; k < 4; k++) g_Array[k] = a[k];
    g_Calls++;
    return i * 2;
}

public OnNothing() {
    g_Calls++;
    return 7;
}

public CallEcho(v) {
    return Test_Echo(v);
}

public CallConcat() {
    Test_Concat(g_Out, sizeof g_Out, "foo", "bar");
    return 1;
}

public CallCapture() {
    // 1.25 as raw bits: the fixture is built without float support.
    new i = 5, Float:f = Float:0x3FA00000, s[] = "abc";
    return Test_Capture("dfs", i, f, s);
}

public CallSetRef() {
    new v = 1;
    Test_SetRef(v);
    return v;
}

public FillPacked() {
    g_Packed = !"packed!";
    return 1;
}

stock strcopy(dest[], const src[], size = sizeof dest) {
    new k = 0;
    while (k < size - 1 && src[k]) {
        dest[k] = src[k];
        k++;
    }
    dest[k] = 0;
    return k;
}
