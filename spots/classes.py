import sys; sys.argv=['x','target/out/d1']; sys.path.insert(0,'spots'); import spots as S, collections
P={'combine':['predict','md5_final','qrencode'],'library':['__udivdi3','__umoddi3','memcpy','memmove'],'earlier':['memset'],'pattern':['DepthwiseConvPerChannel','gsm_enc_Gsm_Short_Term_Analysis_Filter','gsm_dec_Short_Term_Synthesis_Filter'],'registers':['quicksort_swapi','lfs_bd_read','sglib__rbtree_it_compute_current_elem','anagram_BuildWord','md5_update'],'constant':['basicmath___ieee754_powf','cubic_solveCubic'],'tail':['__subsf3','anagram_bzero'],'mixed':['__ltdf2','__gedf2','vli_mmod_fast_secp192r1','arm_fir_q15'],'aha':['benchmark_body']}
a=collections.Counter(); b=collections.Counter(); T=B=0
for n,s in S.files().items():
    if len(s)<2: continue
    i=int(n.split('-')[0]); o,c=S.by_function(s['ours']),S.by_function(s['clang'])
    for k in {*o,*c}:
        d=max(0,o[k]-c[k]); T+=d; B+=d*(i<34)
        if k=='benchmark_body' and i!=20: continue
        a[k]+=d; b[k]+=d*(i<34)
m=362793
print(T,B)
for c,f in P.items():
    x,y=sum(a[k] for k in f),sum(b[k] for k in f)
    if c=='combine': x+=a['benchmark_body']-m; y+=a['benchmark_body']-m
    if c=='registers': x+=m; y+=m
    print(c,len(f),x,f'{100*x/T:.1f}',y,f'{100*y/B:.1f}',{k:(a[k],b[k]) for k in f})
