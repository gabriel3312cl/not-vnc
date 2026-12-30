// Latencia del codificador por hardware segun codec, resolucion, formato y prioridad
#include <VideoToolbox/VideoToolbox.h>
#include <pthread.h>
#include <time.h>
#include <stdio.h>
#include <stdlib.h>
#define N 240
#define WARM 30
static double now(){return clock_gettime_nsec_np(CLOCK_UPTIME_RAW)/1e6;}
static int cmp(const void*a,const void*b){double d=*(double*)a-*(double*)b;return (d>0)-(d<0);}
static uint32_t rnd(uint32_t x){x^=x>>16;x*=0x45d9f3b;x^=x>>16;x*=0x45d9f3b;return x^(x>>16);}
static int ink(int x,int y){return (y%36)<24&&(x%18)<14&&(rnd((x/18)*7919+(y/36)*104729)%5)&&(rnd((x/3)+(y/3)*4001)&1);}
static double t0[N+WARM],t1[N+WARM];static size_t sz[N+WARM];static dispatch_semaphore_t sem;
static void cb(void*a,void*ref,OSStatus st,VTEncodeInfoFlags f,CMSampleBufferRef s){long i=(long)ref;t1[i]=now();sz[i]=(!st&&s)?CMSampleBufferGetTotalSampleSize(s):0;dispatch_semaphore_signal(sem);}
static int num(VTCompressionSessionRef s,CFStringRef k,int v){CFNumberRef n=CFNumberCreate(0,kCFNumberIntType,&v);int e=VTSessionSetProperty(s,k,n);CFRelease(n);return e;}
// burst=0: ritmo 60 fps. burst=1: hasta 3 frames en vuelo, para medir fps maximos
static void run(const char*nm,int W,int H,int codec,int nv12,int low,int speed,int burst){
  const void*k[2]={kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder,kVTVideoEncoderSpecification_EnableLowLatencyRateControl};
  const void*v[2]={kCFBooleanTrue,kCFBooleanTrue};
  CFDictionaryRef spec=CFDictionaryCreate(0,k,v,low?2:1,&kCFTypeDictionaryKeyCallBacks,&kCFTypeDictionaryValueCallBacks);
  VTCompressionSessionRef s;int e=VTCompressionSessionCreate(0,W,H,codec,spec,0,0,cb,0,&s);if(e){printf("%-38s no disponible %d\n",nm,e);return;}
  VTSessionSetProperty(s,kVTCompressionPropertyKey_RealTime,kCFBooleanTrue);VTSessionSetProperty(s,kVTCompressionPropertyKey_AllowFrameReordering,kCFBooleanFalse);
  int es=speed?VTSessionSetProperty(s,kVTCompressionPropertyKey_PrioritizeEncodingSpeedOverQuality,kCFBooleanTrue):0;
  num(s,kVTCompressionPropertyKey_AverageBitRate,150000000);num(s,kVTCompressionPropertyKey_ExpectedFrameRate,60);num(s,kVTCompressionPropertyKey_MaxKeyFrameInterval,100000);
  VTCompressionSessionPrepareToEncodeFrames(s);
  CFDictionaryRef io=CFDictionaryCreate(0,0,0,0,&kCFTypeDictionaryKeyCallBacks,&kCFTypeDictionaryValueCallBacks);const void*ak[1]={kCVPixelBufferIOSurfacePropertiesKey},*av[1]={io};
  CFDictionaryRef at=CFDictionaryCreate(0,ak,av,1,&kCFTypeDictionaryKeyCallBacks,&kCFTypeDictionaryValueCallBacks);
  CVPixelBufferRef pb[8];for(int i=0;i<8;i++){CVPixelBufferCreate(0,W,H,nv12?kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange:kCVPixelFormatType_32BGRA,at,&pb[i]);CVPixelBufferLockBaseAddress(pb[i],0);
    if(nv12){uint8_t*p=CVPixelBufferGetBaseAddressOfPlane(pb[i],0),*c=CVPixelBufferGetBaseAddressOfPlane(pb[i],1);size_t r=CVPixelBufferGetBytesPerRowOfPlane(pb[i],0),q=CVPixelBufferGetBytesPerRowOfPlane(pb[i],1);
      for(int y=0;y<H;y++)for(int x=0;x<W;x++)p[y*r+x]=ink(x,y+i*10)?46:229;for(int y=0;y<H/2;y++)memset(c+y*q,128,W);}
    else{uint8_t*p=CVPixelBufferGetBaseAddress(pb[i]);size_t r=CVPixelBufferGetBytesPerRow(pb[i]);for(int y=0;y<H;y++)for(int x=0;x<W;x++)((uint32_t*)(p+y*r))[x]=ink(x,y+i*10)?0xff202428:0xfff8f8f8;}
    CVPixelBufferUnlockBaseAddress(pb[i],0);}
  sem=dispatch_semaphore_create(0);int infl=0;double next=now();memset(sz,0,sizeof sz);memset(t1,0,sizeof t1);
  for(long i=0;i<N+WARM;i++){if(burst){while(infl>=3){dispatch_semaphore_wait(sem,DISPATCH_TIME_FOREVER);infl--;}}else{double d=next-now();if(d>0)usleep(d*1000);next+=1000./60;}
    t0[i]=now();if(!VTCompressionSessionEncodeFrame(s,pb[i%8],CMTimeMake(i,60),CMTimeMake(1,60),0,(void*)i,0))infl++;}
  VTCompressionSessionCompleteFrames(s,kCMTimeInvalid);
  double T[N],B=0,last=0;int n=0;for(int i=WARM;i<N+WARM;i++)if(sz[i]){T[n++]=t1[i]-t0[i];B+=sz[i];last=t1[i];}
  if(!n){printf("%-38s sin frames\n",nm);}else{qsort(T,n,sizeof*T,cmp);
  if(burst)printf("%-38s max %.0f fps\n",nm,(n-1)*1000/(last-t1[WARM]));
  else printf("%-38s med %5.1f  p95 %5.1f ms  %4.0f Mbps  perdidos %d%s\n",nm,T[n/2],T[(int)(n*.95)],B/n*480/1e6,N-n,es?"  (velocidad no soportada)":"");}
  VTCompressionSessionInvalidate(s);for(int i=0;i<8;i++)CVPixelBufferRelease(pb[i]);}
int main(){pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE,0);int X=kCMVideoCodecType_HEVC,A=kCMVideoCodecType_H264;
 run("HEVC 4K BGRA",3840,2160,X,0,0,0,0);run("HEVC 4K NV12",3840,2160,X,1,0,0,0);run("HEVC 4K BGRA velocidad",3840,2160,X,0,0,1,0);run("HEVC 4K NV12 velocidad",3840,2160,X,1,0,1,0);
 run("HEVC 4K NV12 baja latencia+vel",3840,2160,X,1,1,1,0);
 run("HEVC nativa 3024x1964 NV12",3024,1964,X,1,0,0,0);run("HEVC nativa NV12 velocidad",3024,1964,X,1,0,1,0);run("HEVC nativa BGRA velocidad",3024,1964,X,0,0,1,0);
 run("H264 nativa NV12",3024,1964,A,1,0,0,0);run("H264 nativa NV12 velocidad",3024,1964,A,1,0,1,0);
 run("HEVC 4K NV12",3840,2160,X,1,0,0,1);run("HEVC 4K NV12 velocidad",3840,2160,X,1,0,1,1);run("HEVC nativa NV12",3024,1964,X,1,0,0,1);run("HEVC nativa NV12 velocidad",3024,1964,X,1,0,1,1);}
